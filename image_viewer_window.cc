#include <cmath>
#include <algorithm>
#include <memory>
#include <QDir>
#include <QScrollBar>
#include <QtConcurrent>
#include <QFutureWatcher>
#include <QImageReader>
#include <QGraphicsView>
#include <QGraphicsScene>
#include <QGraphicsPixmapItem>
#include <QGraphicsTextItem>
#include <QMenu>
#include <QAction>
#include <QActionGroup>
#include <QResizeEvent>
#include <QEvent>
#include <QWheelEvent>
#include <QApplication>
#include <QFileInfo>
#include <QFont>
#include <QLabel>
#include <QLayout>
#include <QTextDocument>
#include <QTextOption>
#include <QMouseEvent>
#include <QMovie>
#include <QStatusBar>
#include <QThread>
#include <QTimer>
#include "capture_info.h"
#include "image_decode.h"
#include "common_types.h"
#include "file_size_text.h"
#include "image_viewer_window.h"
#include "window_title_bar.h"

namespace
{
constexpr qreal kZoomStep = 1.2;
constexpr int kWheelNotch = 120;
// 触控板一次滑动会产生连续事件，限制翻图频率。
constexpr int kWheelNavigationIntervalMs = 150;
constexpr int kWheelGestureTimeoutMs = 400;
constexpr int kCursorHideDelayMs = 2000;
constexpr int kIdleReleaseDelayMs = 60 * 1000;
// 短暂最小化或关闭后马上重开时，不必反复释放。
constexpr int kBackgroundReleaseDelayMs = 2000;
constexpr qreal kMinZoom = 0.05;
constexpr qreal kMaxZoom = 32.0;
constexpr int kDefaultSlideshowIntervalMs = 3000;
constexpr qsizetype kPrefetchBytes = 64 * 1024 * 1024;

qsizetype decoded_bytes(QSize size) { return qsizetype{size.width()} * size.height() * 4; }

// 预览区中央的提示文字，绘制时跟随当前主题的文字颜色。
class message_item : public QGraphicsTextItem
{
   public:
    message_item(const QString& text, qreal max_width) : QGraphicsTextItem(text)
    {
        QFont message_font = font();
        message_font.setPointSize(13);
        setFont(message_font);
        QTextOption option = document()->defaultTextOption();
        option.setAlignment(Qt::AlignHCenter);
        document()->setDefaultTextOption(option);
        setTextWidth(std::min(document()->idealWidth(), max_width));
    }

    void paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget* widget) override
    {
        const QColor color = QApplication::palette().color(QPalette::Text);
        if (defaultTextColor() != color)
        {
            setDefaultTextColor(color);
        }
        QGraphicsTextItem::paint(painter, option, widget);
    }
};

}

image_viewer_window::image_viewer_window(QWidget* parent, thumbnail_provider thumbnails, QThread* settings_thread)
    : QMainWindow(parent), settings_thread_(settings_thread), current_index_(-1), view_(nullptr), scene_(nullptr), image_item_(nullptr),
      thumbnails_(std::move(thumbnails)), prev_action_(nullptr), next_action_(nullptr)
{
    setup_ui();
    load_settings();
}

image_viewer_window::~image_viewer_window()
{
    if (!loading_path_.isEmpty()) { image_watcher_->cancel(); }
    if (prefetch_watcher_) { prefetch_watcher_->cancel(); }
    cancel_detail();
    delete tiles_item_;
    clear_movie();
}

void image_viewer_window::setup_ui()
{
    scene_ = new QGraphicsScene(this);
    view_ = new QGraphicsView(this);
    view_->setFrameShape(QFrame::NoFrame);
    view_->setScene(scene_);
    view_->setDragMode(QGraphicsView::ScrollHandDrag);
    view_->setRenderHint(QPainter::Antialiasing);
    view_->setRenderHint(QPainter::SmoothPixmapTransform);
    view_->setViewportUpdateMode(QGraphicsView::SmartViewportUpdate);

    view_->setTransformationAnchor(QGraphicsView::AnchorUnderMouse);
    view_->setResizeAnchor(QGraphicsView::AnchorViewCenter);

    view_->setBackgroundBrush(QApplication::palette().base());

    view_->viewport()->installEventFilter(this);
    view_->installEventFilter(this);

    setCentralWidget(view_);

    image_info_label_ = new QLabel(this);
    image_info_label_->setObjectName("status_image_info");
    image_info_label_->setTextFormat(Qt::PlainText);
    image_info_label_->setAlignment(Qt::AlignLeft | Qt::AlignVCenter);
    image_info_label_->setMargin(0);
    statusBar()->addWidget(image_info_label_);

    zoom_label_ = new QLabel(this);
    zoom_label_->setObjectName("status_zoom");
    zoom_label_->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    zoom_label_->setMargin(0);
    statusBar()->addPermanentWidget(zoom_label_);

    tiles_timer_ = new QTimer(this);
    tiles_timer_->setSingleShot(true);
    tiles_timer_->setInterval(0);
    connect(tiles_timer_, &QTimer::timeout, this, &image_viewer_window::update_tiles);

    // 标题栏不显示窗口标题，解码较慢时在状态栏提示；快速切图不闪烁。
    loading_timer_ = new QTimer(this);
    loading_timer_->setObjectName("loading_hint_timer");
    loading_timer_->setSingleShot(true);
    loading_timer_->setInterval(200);
    connect(loading_timer_, &QTimer::timeout, this, [this]()
    {
        if (holding_frame_) { clear_scene(); }
        image_info_label_->setText(windowTitle());
        if (thumbnails_ && !movie_) { show_loading_thumbnail(image_version::read(current_path_)); }
    });

    slideshow_timer_ = new QTimer(this);
    slideshow_timer_->setSingleShot(true);
    connect(slideshow_timer_, &QTimer::timeout, this, &image_viewer_window::advance_slideshow);

    cursor_timer_ = new QTimer(this);
    cursor_timer_->setSingleShot(true);
    cursor_timer_->setInterval(kCursorHideDelayMs);
    connect(cursor_timer_, &QTimer::timeout, view_, [this]() { view_->viewport()->setCursor(Qt::BlankCursor); });

    cache_idle_timer_ = new QTimer(this);
    cache_idle_timer_->setObjectName("cache_idle_timer");
    cache_idle_timer_->setSingleShot(true);
    connect(cache_idle_timer_, &QTimer::timeout, this, &image_viewer_window::release_idle_memory);

    setup_toolbar();
    update_navigation_buttons();
}

void image_viewer_window::open_from_list(const QStringList& paths, qsizetype index)
{
    if (index < 0 || index >= paths.size()) { return; }
    image_list_ = paths;
    open_at(index);
}

void image_viewer_window::set_image_path(const QString& path)
{
    open_image(path, image_list_.indexOf(path));
}

void image_viewer_window::open_at(qsizetype index, int step)
{
    open_image(image_list_.at(index), index, step);
}

void image_viewer_window::open_image(QString path, qsizetype index, int step)
{
    cancel_detail();
    slideshow_timer_->stop();
    statusBar()->clearMessage();
    previous_path_.clear();
    if (step && image_item_ && !movie_ && path != current_path_)
    {
        previous_path_ = current_path_;
        image_item_ = nullptr;
        holding_frame_ = true;
    }
    else if (!step || !holding_frame_)
    {
        clear_scene();
    }
    current_path_ = path;
    wheel_remainder_ = 0;
    has_manual_zoom_ = false;
    update_view_mode_actions();
    image_info_label_->clear();
    zoom_label_->clear();
    current_index_ = index;
    prefetch_target_ = step ? image_list_.value(index + step) : QString();
    if (!loading_path_.isEmpty() && loading_path_ != path) { image_watcher_->cancel(); }
    if (prefetch_watcher_ && prefetch_path_ != path && prefetch_path_ != prefetch_target_) { prefetch_watcher_->cancel(); }
    update_navigation_buttons();
    emit current_image_changed(path);
    clear_movie();

    if (image_watcher_ == nullptr)
    {
        image_watcher_ = new QFutureWatcher<preview_result>(this);
    }

    setWindowTitle(QString("正在打开 %1…").arg(QFileInfo(path).fileName()));
    if (!holding_frame_ || !loading_timer_->isActive()) { loading_timer_->start(); }

    load_image(path);
}

void image_viewer_window::decode_preview(QPromise<preview_result>& task, preview_result result, qsizetype prefetch_budget, QSize viewport,
                                         QSize overview)
{
    result.decode(viewport, prefetch_budget, [&task]() { return task.isCanceled(); }, overview);
    if (task.isCanceled()) { return; }
    if (!result.image.isNull()) { result.status = image_status(result.source.filePath(), result.original_size); }
    task.addResult(std::move(result));
}

void image_viewer_window::load_image(const QString& path, bool movie_fallback)
{
    if (const auto* cached = cached_preview(path))
    {
        display_preview(*cached);
        return;
    }
    preview_result request(path);
    if (prefetched_preview_ && prefetched_preview_->path == path)
    {
        auto frame = std::move(*prefetched_preview_);
        prefetched_preview_.reset();
        if (frame.version == request.version)
        {
            display_preview(std::move(frame));
            return;
        }
    }
    if (!movie_fallback && is_animated_image(path))
    {
        start_movie(path);
        return;
    }

    if (!movie_fallback) { show_loading_thumbnail(request.version); }
    if (prefetch_path_ == path || !loading_path_.isEmpty()) { return; }
    loading_path_ = path;
    connect(image_watcher_, &QFutureWatcherBase::finished, this, [this, movie_fallback]()
    {
        loading_path_.clear();
        if (image_watcher_->isCanceled())
        {
            if (!current_path_.isEmpty() && !image_item_ && !movie_) { load_image(current_path_); }
            return;
        }
        auto result = image_watcher_->future().takeResult();
        if (current_path_.isEmpty() || image_item_ || movie_) { return; }
        if (current_path_ != result.source.filePath() || !result.is_current())
        {
            load_image(current_path_);
            return;
        }
        if (result.image.isNull())
        {
            display_error(result.error);
            return;
        }
        const preview_frame frame(std::move(result));
        if (!movie_fallback) { cache_preview(frame); }
        display_preview(frame);
    }, Qt::SingleShotConnection);
    image_watcher_->setFuture(QtConcurrent::run(decode_preview, std::move(request), 0, preview_viewport(), overview_viewport()));
}

const preview_frame* image_viewer_window::cached_preview(const QString& path)
{
    if (const auto* full = preview_cache_.find(path)) { return full; }
    const auto* reduced = reduced_cache_.find(path);
    if (reduced && reduced->tile_correction) { return reduced; }
    const QSize viewport = preview_viewport();
    if (!reduced || viewport.isEmpty()) { return nullptr; }
    // 窗口或查看模式变化后，不够清晰的分级帧不能代替重新解码。
    const auto required = QSizeF(reduced->original_size).scaled(viewport, Qt::KeepAspectRatio);
    const auto size = reduced->pixmap.size();
    return size.width() >= required.width() && size.height() >= required.height() ? reduced : nullptr;
}

void image_viewer_window::cache_preview(const preview_frame& frame)
{
    if (frame.pixmap.size() == frame.original_size) { preview_cache_.insert_decoded(frame); }
    // 单帧过大时保留已有的较小档位，不挤掉其他图片。
    else if (frame.decoded_bytes <= kReducedCacheBytes / 4) { reduced_cache_.insert_decoded(frame); }
}

void image_viewer_window::display_preview(preview_frame frame)
{
    displayed_version_ = frame.version;
    tile_correction_ = frame.tile_correction;
    display_image(frame.pixmap, frame.status, frame.original_size);
    resume_prefetch(frame.decoded_bytes);
    schedule_memory_release();
}

void image_viewer_window::resume_prefetch(qsizetype displayed_bytes)
{
    if (displayed_bytes + kPrefetchBytes <= kPreviewCacheBytes) { prefetch(prefetch_target_); }
    else { prefetch_target_.clear(); }
}

void image_viewer_window::clear_preview_cache()
{
    if (prefetch_watcher_) { prefetch_watcher_->cancel(); }
    if (holding_frame_) { clear_scene(); }
    drop_cached_previews();
    previous_path_.clear();
    prefetch_target_.clear();
}

void image_viewer_window::drop_cached_previews()
{
    prefetched_preview_.reset();
    preview_cache_.clear();
    reduced_cache_.clear();
}

void image_viewer_window::schedule_memory_release()
{
    cache_idle_timer_->start(isVisible() && !minimized_ ? kIdleReleaseDelayMs : kBackgroundReleaseDelayMs);
}

void image_viewer_window::release_idle_memory()
{
    if (isVisible() && !minimized_) { preview_cache_.make_room(kPreviewCacheBytes - kReducedCacheBytes - kIdleCacheBytes); }
    else
    {
        // 最小化后仅保留上次翻过的小帧，回看时仍检查文件版本和所需分辨率。
        if (minimized_ && !previous_path_.isEmpty())
        {
            constexpr qsizetype kBacktrackBytes = 8 * 1024 * 1024;
            prefetched_preview_.reset();
            if (preview_cache_.keep_only(previous_path_, kBacktrackBytes)) { reduced_cache_.clear(); }
            else { reduced_cache_.keep_only(previous_path_, kBacktrackBytes); }
        }
        else { drop_cached_previews(); }
        delete tiles_item_;
    }
    QThreadPool::globalInstance()->start(release_free_memory, -1);
}

// 最小化后画面不可见，暂停动画、幻灯片和预取，恢复时从原处继续。
void image_viewer_window::update_minimized_state()
{
    if (minimized_ == isMinimized()) { return; }
    minimized_ = isMinimized();
    if (minimized_)
    {
        if (prefetch_watcher_ && prefetch_path_ != current_path_) { prefetch_watcher_->cancel(); }
        if (movie_) { movie_->setPaused(true); }
        if (tiles_item_) { tiles_item_->pause(); }
    }
    else
    {
        // 已播完的动画不能重新启动。
        if (movie_ && movie_->state() == QMovie::Paused) { movie_->setPaused(false); }
        if (image_item_ && !movie_) { prefetch(prefetch_target_); }
    }
    update_slideshow_timer();
}

void image_viewer_window::prefetch(const QString& path)
{
    if (minimized_ || path.isEmpty() || path == loading_path_ || prefetch_watcher_ || detail_fills_budget() || cached_preview(path) ||
        (prefetched_preview_ && prefetched_preview_->path == path))
    {
        return;
    }
    prefetch_path_ = path;
    auto* watcher = new QFutureWatcher<preview_result>(this);
    prefetch_watcher_ = watcher;
    connect(watcher, &QFutureWatcherBase::finished, this, [this, watcher, path]()
    {
        watcher->deleteLater();
        prefetch_watcher_ = nullptr;
        prefetch_path_.clear();
        const bool requested = path == current_path_ && !image_item_ && !movie_;
        if (watcher->isCanceled())
        {
            if (image_item_ && !movie_) { prefetch(prefetch_target_); }
            else if (!current_path_.isEmpty() && !movie_) { load_image(current_path_); }
            return;
        }
        if (!requested && path != prefetch_target_) { return; }
        auto result = watcher->future().takeResult();
        if (result.image.isNull() || !result.is_current())
        {
            if (requested && loading_path_.isEmpty()) { load_image(path); }
            return;
        }
        const preview_frame frame(std::move(result));
        cache_preview(frame);
        if (requested)
        {
            display_preview(frame);
            return;
        }
        prefetched_preview_.reset();
        if (!cached_preview(path)) { prefetched_preview_ = frame; }
    });
    watcher->setFuture(QtConcurrent::run([path, viewport = preview_viewport(), overview = overview_viewport()](QPromise<preview_result>& task)
    {
        decode_preview(task, preview_result(path), kPrefetchBytes, viewport, overview);
    }));
}

void image_viewer_window::display_error(const QString& error)
{
    loading_timer_->stop();
    image_info_label_->clear();
    setWindowTitle("加载图片失败");
    clear_scene();
    auto* text_item = new message_item(QString("加载图片失败：\n%1").arg(error), view_->viewport()->width() * 0.8);
    scene_->addItem(text_item);
    const QRectF text_rect = text_item->boundingRect();
    text_item->setPos(-text_rect.width() / 2, -text_rect.height() / 2);
    scene_->setSceneRect(text_item->sceneBoundingRect());
    view_->resetTransform();
    view_->centerOn(text_item);
    update_slideshow_timer();
}

void image_viewer_window::set_image_list(const QStringList& paths)
{
    if (holding_frame_) { clear_scene(); }
    prefetch_target_.clear();
    image_list_ = paths;
    current_index_ = image_list_.indexOf(current_path_);
    update_position();
}

void image_viewer_window::append_images(const QStringList& paths)
{
    const auto first = image_list_.size();
    image_list_.append(paths);
    if (current_index_ < 0) { current_index_ = image_list_.indexOf(current_path_, first); }
    update_position();
}

void image_viewer_window::remove_image_path(const QString& path)
{
    if (prefetch_target_ == path) { prefetch_target_.clear(); }
    const auto index = image_list_.indexOf(path);
    if (index < 0) { return; }
    if (holding_frame_) { clear_scene(); }
    image_list_.removeAt(index);
    if (image_list_.empty())
    {
        close();
    }
    else if (index == current_index_)
    {
        open_at(std::min(index, image_list_.size() - 1));
    }
    else
    {
        if (index < current_index_) { --current_index_; }
        update_position();
    }
}

void image_viewer_window::load_settings()
{
    if (!restoreGeometry(settings_.value("viewer_window/geometry").toByteArray()))
    {
        resize(1200, 800);
    }
    const int saved_view_mode = settings_.value("viewer_window/view_mode", static_cast<int>(view_mode::fit_window)).toInt();
    current_view_mode_ = saved_view_mode == static_cast<int>(view_mode::actual_size) ||
                         saved_view_mode == static_cast<int>(view_mode::fit_width)
                             ? static_cast<view_mode>(saved_view_mode)
                             : view_mode::fit_window;
    const int interval = settings_.value("viewer_window/slideshow_interval_ms", kDefaultSlideshowIntervalMs).toInt();
    const bool valid = interval >= kMinSlideshowIntervalMs && interval <= kMaxSlideshowIntervalMs;
    set_slideshow_interval(valid ? interval : kDefaultSlideshowIntervalMs);
    slideshow_loop_action_->setChecked(settings_.value("viewer_window/slideshow_loop_enabled", false).toBool());
    update_view_mode_actions();
}

void image_viewer_window::save_settings()
{
    std::unique_ptr<QSettings> pending;
    const auto save_if_changed = [this, &pending](const QString& key, const QVariant& value)
    {
        if (settings_.value(key) == value) { return; }
        if (!pending && settings_thread_ && settings_thread_->isRunning())
        {
            pending = std::make_unique<QSettings>(settings_.organizationName(), settings_.applicationName());
        }
        (pending ? *pending : settings_).setValue(key, value);
    };
    save_if_changed("viewer_window/geometry", saveGeometry());
    save_if_changed("viewer_window/view_mode", static_cast<int>(current_view_mode_));
    save_if_changed("viewer_window/slideshow_interval_ms", slideshow_timer_->interval());
    save_if_changed("viewer_window/slideshow_loop_enabled", slideshow_loop_action_->isChecked());
    if (pending)
    {
        pending->moveToThread(settings_thread_);
        pending.release()->deleteLater();
    }
}

void image_viewer_window::clear_scene()
{
    scene_->clear();
    image_item_ = nullptr;
    thumbnail_item_ = nullptr;
    if (holding_frame_)
    {
        holding_frame_ = false;
        update_navigation_buttons();
    }
}

void image_viewer_window::show_loading_thumbnail(image_version version)
{
    if (!thumbnails_) { return; }
    const auto thumbnail = thumbnails_(current_path_, current_index_, version);
    if (thumbnail_item_ && thumbnail_item_->pixmap().cacheKey() == thumbnail.pixmap.cacheKey()) { return; }
    if (thumbnail_item_ || (holding_frame_ && !thumbnail.pixmap.isNull())) { clear_scene(); }
    if (thumbnail.pixmap.isNull()) { return; }

    thumbnail_item_ = scene_->addPixmap(thumbnail.pixmap);
    thumbnail_item_->setTransformationMode(Qt::SmoothTransformation);
    thumbnail_item_->setShapeMode(QGraphicsPixmapItem::BoundingRectShape);
    const auto size = thumbnail.pixmap.deviceIndependentSize();
    thumbnail_item_->setTransform(QTransform::fromScale(thumbnail.original_size.width() / size.width(),
                                                        thumbnail.original_size.height() / size.height()));
    scene_->setSceneRect(thumbnail_item_->sceneBoundingRect());
    apply_auto_view();
}

void image_viewer_window::display_image(const QPixmap& pixmap, const QString& status, QSize original_size)
{
    loading_timer_->stop();
    if (thumbnail_item_ || holding_frame_) { clear_scene(); }
    image_item_ = scene_->addPixmap(pixmap);
    original_size_ = original_size;
    if (pixmap.size() != original_size) { image_item_->setTransformationMode(Qt::SmoothTransformation); }
    orientation_.reset();
    has_manual_zoom_ = false;
    apply_image_transform();
    image_info_label_->setText(status);
    update_title();
    update_slideshow_timer();
}

void image_viewer_window::update_title()
{
    if (image_item_ == nullptr)
    {
        return;
    }

    const QSize size = original_size_;
    // 一次替换全部占位符，避免文件名中的 %1 等内容被再次替换。
    setWindowTitle(QString("Viewer - %1 (%2x%3) [%4/%5]")
                       .arg(QFileInfo(current_path_).fileName(),
                            QString::number(size.width()),
                            QString::number(size.height()),
                            QString::number(current_index_ + 1),
                            QString::number(image_list_.size())));
}

void image_viewer_window::update_position()
{
    update_navigation_buttons();
    update_title();
}

QString image_viewer_window::image_status(const QString& path, const QSize& image_size)
{
    QFileInfo file_info(path);
    QImageReader reader(path);
    QSize source_size = reader.size();
    QString image_format = QString::fromLatin1(reader.format()).toUpper();
    if (image_format.isEmpty())
    {
        image_format = file_info.suffix().toUpper();
    }

    capture_info info = read_capture_info(path);
    info.fill_missing(reader);
    const auto native = reader.transformation();
    if (native.testFlag(QImageIOHandler::TransformationRotate90) ||
        (native == QImageIOHandler::TransformationNone && info.orientation.m11() == 0))
    {
        source_size.transpose();
    }

    QStringList info_parts = {
        file_info.fileName(),
        image_format,
        QString("%1x%2").arg(image_size.width()).arg(image_size.height()),
        file_size_text(file_info.size())};

    if (!info.time.isEmpty())
    {
        info_parts.append(info.time);
    }

    if (!info.model.isEmpty())
    {
        if (!info.make.isEmpty() && !info.model.startsWith(info.make, Qt::CaseInsensitive))
        {
            info_parts.append(QString("%1 %2").arg(info.make, info.model));
        }
        else
        {
            info_parts.append(info.model);
        }
    }
    else if (!info.make.isEmpty())
    {
        info_parts.append(info.make);
    }

    if (source_size.isValid() && source_size != image_size)
    {
        const double estimated_mb =
            (static_cast<double>(source_size.width()) * source_size.height() * 4.0) / (1024.0 * 1024.0);
        if (estimated_mb > kMaxImageAllocMB)
        {
            info_parts.append(
                QString("原图 %1x%2，已按内存限制缩小加载")
                    .arg(source_size.width())
                    .arg(source_size.height()));
        }
    }

    return info_parts.join(" | ");
}

QSize image_viewer_window::preview_viewport() const
{
    if (current_view_mode_ == view_mode::actual_size) { return {}; }
    QSize bounds = overview_viewport();
    // 适宽时高度不限，只由宽度决定解码尺寸。
    if (current_view_mode_ == view_mode::fit_width) { bounds.setHeight(QWIDGETSIZE_MAX); }
    return bounds;
}

QSize image_viewer_window::overview_viewport() const
{
    return (isVisible() ? view_->viewport()->size() : size()) * view_->devicePixelRatioF();
}

void image_viewer_window::show_tiles(int divisor)
{
    if (minimized_) { return; }
    tile_divisor_ = divisor;
    if (!tiles_item_)
    {
        tiles_item_ = new jpeg_tiles_item(current_path_, displayed_version_, original_size_, *tile_correction_);
        tiles_item_->setTransform(orientation_);
        scene_->addItem(tiles_item_);
        // 以图层为接收者，图层删除后滚动不再触发。
        for (const auto* bar : {view_->horizontalScrollBar(), view_->verticalScrollBar()})
        {
            connect(bar, &QScrollBar::valueChanged, tiles_item_, [this]() { tiles_timer_->start(); });
        }
        // 信号排队期间可能已换图，只处理当前图层发出的信号。
        const auto is_current = [this, source = tiles_item_]() { return source && source == tiles_item_; };
        connect(tiles_item_, &jpeg_tiles_item::source_changed, this,
                [this, is_current]() { if (is_current()) { set_image_path(current_path_); } }, Qt::QueuedConnection);
        connect(tiles_item_, &jpeg_tiles_item::decode_failed, this,
                [this, is_current]() { if (is_current()) { abandon_tiles(); } }, Qt::QueuedConnection);
    }
    // 调整视图会连续改变滚动位置，等本轮事件结束后只按最终位置请求。
    tiles_timer_->start();
}

void image_viewer_window::update_tiles()
{
    if (!tiles_item_ || minimized_) { return; }
    const auto visible = view_->mapToScene(view_->viewport()->rect()).boundingRect();
    if (!tiles_item_->show_region(tiles_item_->mapRectFromScene(visible), tile_divisor_)) { abandon_tiles(); }
}

// 图块无法读取或可见范围超出预算时，这张图片退回整图解码。
void image_viewer_window::abandon_tiles()
{
    tile_correction_.reset();
    delete tiles_item_;
    ensure_resolution();
}

void image_viewer_window::cancel_detail()
{
    if (!detail_watcher_) { return; }
    detail_watcher_->cancel();
    detail_watcher_ = nullptr;
}

bool image_viewer_window::detail_fills_budget() const
{
    return detail_watcher_ && decoded_bytes(detail_size_) + kPrefetchBytes > kPreviewCacheBytes;
}

void image_viewer_window::ensure_resolution()
{
    if (!image_item_ || movie_) { return; }
    const QSize size = image_item_->pixmap().size();
    const qreal scale = view_->transform().m11() * view_->devicePixelRatioF();
    if (size == original_size_) { return; }
    const QSizeF required = QSizeF(original_size_) * scale;
    const auto covers = [&required](QSize decoded) { return decoded.width() >= required.width() && decoded.height() >= required.height(); };
    if (covers(size))
    {
        delete tiles_item_;
        if (!detail_watcher_) { return; }
        cancel_detail();
        prefetch(prefetch_target_);
        return;
    }
    const QSize target = reduced_jpeg_size(original_size_, required);
    if (tile_correction_)
    {
        show_tiles(qRound(qreal(original_size_.width()) / target.width()));
        return;
    }
    if (detail_watcher_ && (detail_size_ == original_size_ || covers(detail_size_))) { return; }
    cancel_detail();

    auto* watcher = new QFutureWatcher<preview_result>(this);
    detail_watcher_ = watcher;
    detail_size_ = target;
    // 只停掉进行中的预取，已完成的缩小预览占用很少，留着保证翻页流畅。
    if (prefetch_watcher_ && detail_fills_budget()) { prefetch_watcher_->cancel(); }
    preview_cache_.make_room(decoded_bytes(target) + kPrefetchBytes);
    connect(watcher, &QFutureWatcherBase::finished, this, [this, watcher]()
    {
        watcher->deleteLater();
        if (watcher != detail_watcher_) { return; }
        detail_watcher_ = nullptr;
        auto result = watcher->future().takeResult();
        if (!(result.version == displayed_version_) || !result.is_current())
        {
            set_image_path(current_path_);
            return;
        }
        if (result.image.isNull())
        {
            display_error(result.error);
            return;
        }
        const preview_frame frame(std::move(result));
        cache_preview(frame);
        image_item_->setPixmap(frame.pixmap);
        update_item_transform();
        if (frame.pixmap.size() == original_size_) { image_item_->setTransformationMode(Qt::FastTransformation); }
        resume_prefetch(frame.decoded_bytes);
    });
    watcher->setFuture(QtConcurrent::run(decode_preview, preview_result(current_path_), 0, target, QSize()));
}

void image_viewer_window::update_zoom_status()
{
    ensure_resolution();
    const qreal scale = view_->transform().m11();
    zoom_label_->setText(QString("%1%").arg(scale * 100.0, 0, 'f', 0));
}

void image_viewer_window::update_item_transform()
{
    const auto size = image_item_->pixmap().size();
    image_item_->setTransform(QTransform::fromScale(qreal(original_size_.width()) / size.width(),
                                                    qreal(original_size_.height()) / size.height()) * orientation_);
    if (tiles_item_) { tiles_item_->setTransform(orientation_); }
}

void image_viewer_window::apply_image_transform()
{
    if (image_item_ == nullptr)
    {
        return;
    }

    image_item_->setTransformOriginPoint(image_item_->boundingRect().center());
    update_item_transform();
    scene_->setSceneRect(image_item_->sceneBoundingRect());

    if (has_manual_zoom_)
    {
        view_->centerOn(image_item_);
        update_zoom_status();
        return;
    }

    apply_auto_view();
}

void image_viewer_window::clear_movie()
{
    if (movie_ == nullptr)
    {
        return;
    }

    movie_->stop();
    movie_->deleteLater();
    movie_ = nullptr;
}

void image_viewer_window::start_movie(const QString& path)
{
    clear_scene();
    movie_ = new QMovie(path, QByteArray(), this);
    movie_->setCacheMode(QMovie::CacheNone);

    if (!movie_->isValid())
    {
        clear_movie();
        load_image(path, true);
        return;
    }

    connect(movie_,
            &QMovie::frameChanged,
            this,
            [this, path, orientation = read_capture_info(path).orientation](int)
            {
                if (movie_ == nullptr || current_path_ != path)
                {
                    return;
                }

                QPixmap pixmap = movie_->currentPixmap().transformed(orientation);
                if (pixmap.isNull())
                {
                    return;
                }

                if (image_item_ == nullptr)
                {
                    display_image(pixmap, image_status(path, pixmap.size()), pixmap.size());
                    return;
                }

                original_size_ = pixmap.size();
                image_item_->setPixmap(pixmap);
                scene_->setSceneRect(image_item_->sceneBoundingRect());
            });

    // 没有任何可解码帧时交给静态解码，由它统一显示图片或失败提示。
    connect(movie_,
            &QMovie::finished,
            this,
            [this, path]()
            {
                if (image_item_ == nullptr)
                {
                    clear_movie();
                    load_image(path, true);
                }
            });

    movie_->start();
    if (movie_ && minimized_) { movie_->setPaused(true); }
}

void image_viewer_window::update_view_mode_actions()
{
    for (auto* action : view_mode_group_->actions())
    {
        action->setChecked(!has_manual_zoom_ && action->data().toInt() == static_cast<int>(current_view_mode_));
    }
    full_screen_action_->setChecked(isFullScreen());
}

void image_viewer_window::apply_auto_view()
{
    auto* item = thumbnail_item_ ? thumbnail_item_ : image_item_;
    if (!item) { return; }

    view_->resetTransform();
    const auto mode = thumbnail_item_ ? view_mode::fit_window : current_view_mode_;
    const QSize viewport_size = view_->viewport()->size();
    const QRectF image_rect = item->sceneBoundingRect();

    if (mode == view_mode::fit_width && image_rect.width() > viewport_size.width())
    {
        const qreal scale = viewport_size.width() / image_rect.width();
        view_->scale(scale, scale);
    }
    else if (mode == view_mode::fit_window &&
             (image_rect.width() > viewport_size.width() || image_rect.height() > viewport_size.height()))
    {
        view_->fitInView(item, Qt::KeepAspectRatio);
    }
    view_->centerOn(item);
    if (image_item_) { update_zoom_status(); }
}

void image_viewer_window::resizeEvent(QResizeEvent* event)
{
    QMainWindow::resizeEvent(event);

    if (!has_manual_zoom_) { apply_auto_view(); }
}

bool image_viewer_window::event(QEvent* event)
{
    if (event->type() == QEvent::WindowBlocked || event->type() == QEvent::WindowUnblocked)
    {
        blocked_by_dialog_ = event->type() == QEvent::WindowBlocked;
        update_slideshow_timer();
    }
    const bool handled = QMainWindow::event(event);
    if (event->type() == QEvent::ScreenChangeInternal
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
        || event->type() == QEvent::DevicePixelRatioChange
#endif
    )
    {
        ensure_resolution();
    }
    if (event->type() == QEvent::Show || event->type() == QEvent::Hide || event->type() == QEvent::WindowStateChange)
    {
        update_minimized_state();
        schedule_memory_release();
        // 不可见期间图块会停止解码或被释放，重新显示时补齐。
        if (tile_correction_ && isVisible() && !minimized_) { ensure_resolution(); }
    }
    return handled;
}

void image_viewer_window::changeEvent(QEvent* event)
{
    QMainWindow::changeEvent(event);
    // 全屏状态也会被系统或其他窗口操作改变，菜单勾选以实际状态为准。
    if (event->type() == QEvent::WindowStateChange)
    {
        update_view_mode_actions();
        set_bars_visible(!isFullScreen());
        view_->viewport()->setCursor(Qt::OpenHandCursor);
        if (isFullScreen())
        {
            cursor_timer_->start();
        }
        else
        {
            cursor_timer_->stop();
        }
    }
}

void image_viewer_window::set_bars_visible(bool visible)
{
    menuWidget()->setVisible(visible);
    statusBar()->setVisible(visible);
    // 窗口尺寸没有变化，不会触发 resizeEvent，这里按新的画面区域重新适应。
    layout()->activate();
    if (!has_manual_zoom_)
    {
        apply_auto_view();
    }
}

// 全屏时指针移到顶端显示工具栏，移回画面后隐藏；静止片刻隐藏指针。
void image_viewer_window::track_full_screen_pointer(const QMouseEvent& event)
{
    const QPoint position = event.globalPosition().toPoint();
    if (!isFullScreen() || position == pointer_position_)
    {
        return;
    }
    pointer_position_ = position;
    if (event.buttons() != Qt::NoButton)
    {
        return;
    }
    view_->viewport()->setCursor(Qt::OpenHandCursor);
    cursor_timer_->start();

    constexpr int kRevealEdge = 2;
    // 工具栏显示后画面下移，指针离开工具栏一段距离再隐藏，避免在边缘闪烁。
    constexpr int kHideDistance = 24;
    if (!menuWidget()->isVisible())
    {
        if (event.position().y() <= kRevealEdge)
        {
            // 在当前鼠标事件结束后再移动画布，否则 Qt 会漏发返回画布的 Enter 事件。
            QTimer::singleShot(0, this, [this, position]()
            {
                if (isVisible() && isFullScreen() && pointer_position_ == position) { set_bars_visible(true); }
            });
        }
    }
    else if (event.position().y() > kHideDistance)
    {
        set_bars_visible(false);
    }
}

void image_viewer_window::track_preview_menu(QMenu* menu)
{
    connect(menu, &QMenu::aboutToShow, this, [this]()
    {
        ++open_menus_;
        update_slideshow_timer();
    });
    connect(menu, &QMenu::aboutToHide, this, [this]()
    {
        --open_menus_;
        update_slideshow_timer();
    });
}

bool image_viewer_window::eventFilter(QObject* watched, QEvent* event)
{
    if (watched == view_->viewport() && event->type() == QEvent::MouseButtonPress)
    {
        const auto button = static_cast<QMouseEvent*>(event)->button();
        if (button == Qt::BackButton)
        {
            load_prev_image();
            return true;
        }
        if (button == Qt::ForwardButton)
        {
            load_next_image();
            return true;
        }
    }
    if (watched == view_->viewport())
    {
        if (event->type() == QEvent::MouseMove)
        {
            track_full_screen_pointer(*static_cast<QMouseEvent*>(event));
        }
        else if (event->type() == QEvent::MouseButtonDblClick && static_cast<QMouseEvent*>(event)->button() == Qt::LeftButton)
        {
            toggle_actual_size();
            return true;
        }
        else if (event->type() == QEvent::ContextMenu)
        {
            context_menu_->exec(static_cast<QContextMenuEvent*>(event)->globalPos());
            return true;
        }
        else if (event->type() == QEvent::NativeGesture)
        {
            const auto* gesture = static_cast<QNativeGestureEvent*>(event);
            if (gesture->gestureType() == Qt::ZoomNativeGesture)
            {
                zoom_by(1.0 + std::max(gesture->value(), -0.5));
                return true;
            }
        }
    }
    if (event->type() == QEvent::KeyPress)
    {
        auto* key_event = static_cast<QKeyEvent*>(event);
        const bool plain_key = key_event->modifiers() == Qt::NoModifier;
        if (plain_key && key_event->key() == Qt::Key_H)
        {
            load_prev_image();
            return true;
        }
        if (plain_key && key_event->key() == Qt::Key_L)
        {
            load_next_image();
            return true;
        }
        if (plain_key && key_event->key() == Qt::Key_Q)
        {
            close();
            return true;
        }
        if (plain_key && key_event->key() == Qt::Key_F)
        {
            toggle_full_screen();
            return true;
        }
        if (plain_key && key_event->key() == Qt::Key_0)
        {
            set_view_mode(view_mode::fit_window);
            return true;
        }
        if ((key_event->key() == Qt::Key_Plus || key_event->key() == Qt::Key_Equal)
            && (key_event->modifiers() == Qt::NoModifier || key_event->modifiers() == Qt::ShiftModifier))
        {
            zoom_in();
            return true;
        }
        if (plain_key && key_event->key() == Qt::Key_Minus)
        {
            zoom_out();
            return true;
        }
        if (key_event->key() == Qt::Key_Left)
        {
            load_prev_image();
            return true;
        }
        if (key_event->key() == Qt::Key_Right)
        {
            load_next_image();
            return true;
        }
    }

    if (watched == view_->viewport() && event->type() == QEvent::Wheel)
    {
        if (handle_wheel(*static_cast<QWheelEvent*>(event)))
        {
            return true;
        }
    }

    return QMainWindow::eventFilter(watched, event);
}

bool image_viewer_window::handle_wheel(const QWheelEvent& event)
{
    // 只有像素位移时按 Qt 平台插件的惯例换算，每像素相当于 2 个角度单位。
    const qint64 delta = event.angleDelta().isNull() ? qint64{event.pixelDelta().y()} * 2 : event.angleDelta().y();
    if (delta == 0)
    {
        return false;
    }
    if (event.modifiers().testFlag(Qt::ControlModifier))
    {
        wheel_remainder_ = 0;
        // 触控板和高精度滚轮的位移不足一格，按比例缩放才不会过快。
        zoom_by(std::pow(kZoomStep, static_cast<qreal>(delta) / kWheelNotch));
        return true;
    }
    const auto scrollable = [](const QScrollBar* bar) { return bar->maximum() > bar->minimum(); };
    if (event.modifiers() != Qt::NoModifier || scrollable(view_->verticalScrollBar()) || scrollable(view_->horizontalScrollBar()))
    {
        wheel_remainder_ = 0;
        return false;
    }
    if (event.phase() == Qt::ScrollMomentum) { return true; }
    const bool positive = delta > 0;
    if (event.phase() == Qt::ScrollBegin || (wheel_remainder_ > 0) != positive ||
        (wheel_motion_.isValid() && wheel_motion_.elapsed() >= kWheelGestureTimeoutMs))
    {
        wheel_remainder_ = 0;
    }
    if (wheel_navigation_.isValid() && positive == last_wheel_positive_ &&
        wheel_navigation_.elapsed() < kWheelNavigationIntervalMs)
    {
        return true;
    }
    const auto motion = wheel_remainder_ + delta;
    if (std::abs(motion) < kWheelNotch)
    {
        wheel_remainder_ = static_cast<int>(motion);
        wheel_motion_.start();
    }
    else
    {
        wheel_remainder_ = 0;
        last_wheel_positive_ = positive;
        wheel_navigation_.start();
        navigate_image(motion > 0 ? -1 : 1);
    }
    return true;
}

// 双击在原始大小和适应窗口之间切换，只影响当前图片。
void image_viewer_window::toggle_actual_size()
{
    if (image_item_ == nullptr)
    {
        return;
    }
    if (has_manual_zoom_)
    {
        has_manual_zoom_ = false;
        update_view_mode_actions();
        apply_auto_view();
        return;
    }
    const qreal current = view_->transform().m11();
    if (!qFuzzyCompare(current, 1.0))
    {
        zoom_by(1.0 / current);
    }
    else if (current_view_mode_ != view_mode::fit_window)
    {
        set_view_mode(view_mode::fit_window);
    }
}

void image_viewer_window::zoom_by(qreal factor)
{
    if (!image_item_) { return; }
    if (!has_manual_zoom_)
    {
        has_manual_zoom_ = true;
        update_view_mode_actions();
    }
    const qreal current = view_->transform().m11();
    // 适应窗口得到的比例可能已在范围外，此时不强行拉回，只阻止继续远离。
    const qreal target = std::clamp(current * factor, std::min(current, kMinZoom), std::max(current, kMaxZoom));
    view_->scale(target / current, target / current);
    update_zoom_status();
}

void image_viewer_window::zoom_in() { zoom_by(kZoomStep); }

void image_viewer_window::zoom_out() { zoom_by(1.0 / kZoomStep); }

void image_viewer_window::load_prev_image() { navigate_image(-1); }

void image_viewer_window::load_next_image() { navigate_image(1); }

void image_viewer_window::set_view_mode(view_mode mode)
{
    current_view_mode_ = mode;
    has_manual_zoom_ = false;
    update_view_mode_actions();
    apply_auto_view();
}

void image_viewer_window::toggle_full_screen()
{
    if (!isFullScreen())
    {
        maximized_before_full_screen_ = isMaximized();
        geometry_before_full_screen_ = normalGeometry();
        showFullScreen();
    }
    else if (maximized_before_full_screen_)
    {
        showMaximized();
    }
    else
    {
        showNormal();
        if (geometry_before_full_screen_.isValid())
        {
            setGeometry(geometry_before_full_screen_);
        }
    }
    update_view_mode_actions();
}

void image_viewer_window::rotate_left() { change_orientation(QTransform().rotate(-90)); }

void image_viewer_window::rotate_right() { change_orientation(QTransform().rotate(90)); }

void image_viewer_window::flip_horizontal() { change_orientation(QTransform::fromScale(-1, 1)); }

void image_viewer_window::flip_vertical() { change_orientation(QTransform::fromScale(1, -1)); }

void image_viewer_window::change_orientation(const QTransform& screen_change)
{
    // 右乘使新变换作用于当前画面，因此始终以屏幕方向为准。
    orientation_ *= screen_change;
    apply_image_transform();
}

void image_viewer_window::update_slideshow_timer()
{
    // 等原图或失败提示就绪后再开始计时。
    if (!minimized_ && !blocked_by_dialog_ && open_menus_ == 0 && slideshow_action_->isChecked() &&
        !thumbnail_item_ && !holding_frame_ && !scene_->items().isEmpty())
    {
        slideshow_timer_->start();
    }
    else
    {
        slideshow_timer_->stop();
    }
}

void image_viewer_window::advance_slideshow()
{
    const auto count = image_list_.size();
    const bool at_end = current_index_ >= count - 1;
    if (current_index_ < 0 || (at_end && !slideshow_loop_action_->isChecked()))
    {
        slideshow_action_->setChecked(false);
        return;
    }

    if (count == 1)
    {
        update_slideshow_timer();
        return;
    }

    open_at(at_end ? 0 : current_index_ + 1, 1);
}

void image_viewer_window::navigate_image(int delta)
{
    if (current_index_ < 0) { return; }
    const auto new_idx = current_index_ + delta;

    if (new_idx < 0 || new_idx >= image_list_.size())
    {
        statusBar()->showMessage(new_idx < 0 ? "已经是第一张" : "已经是最后一张", 2000);
        return;
    }

    open_at(new_idx, delta);
}

void image_viewer_window::update_navigation_buttons()
{
    bool has_prev = current_index_ > 0;
    bool has_next = current_index_ >= 0 && current_index_ < image_list_.size() - 1;

    prev_action_->setEnabled(has_prev);
    next_action_->setEnabled(has_next);
    for (auto* action : {copy_path_action_, reveal_action_, trash_action_})
    {
        action->setEnabled(!current_path_.isEmpty() && !holding_frame_);
    }
    position_label_->setText(current_index_ < 0 ? QString() : QString("%1 / %2").arg(current_index_ + 1).arg(image_list_.size()));
}

void image_viewer_window::keyPressEvent(QKeyEvent* event)
{
    switch (event->key())
    {
        case Qt::Key_Left:
        case Qt::Key_Backspace:
            load_prev_image();
            break;
        case Qt::Key_Right:
        case Qt::Key_Space:
            load_next_image();
            break;
        case Qt::Key_Home:
        case Qt::Key_End:
            if (!image_list_.empty())
            {
                const bool home = event->key() == Qt::Key_Home;
                open_at(home ? 0 : image_list_.size() - 1, home ? -1 : 1);
            }
            break;
        case Qt::Key_Escape:
            if (isFullScreen()) { toggle_full_screen(); }
            else { close(); }
            break;
        default:
            QMainWindow::keyPressEvent(event);
    }
}

void image_viewer_window::closeEvent(QCloseEvent* event)
{
    save_settings();
    cancel_detail();
    loading_timer_->stop();
    clear_movie();

    if (!loading_path_.isEmpty()) { image_watcher_->cancel(); }
    clear_scene();
    clear_preview_cache();
    current_path_.clear();
    image_list_ = QStringList();
    current_index_ = -1;
    slideshow_action_->setChecked(false);
    image_info_label_->clear();
    zoom_label_->clear();
    has_manual_zoom_ = false;
    update_navigation_buttons();
    update_view_mode_actions();
    QMainWindow::closeEvent(event);
}
