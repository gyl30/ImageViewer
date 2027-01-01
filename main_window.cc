#include <QtConcurrentRun>
#include <QAction>
#include <QAbstractButton>
#include <QKeySequence>
#include <QDir>
#include <QStatusBar>
#include <QCoreApplication>
#include <QFileInfo>
#include <QFile>
#include <QFontMetrics>
#include <QMenu>
#include <QMimeData>
#include <QMessageBox>
#include <QVBoxLayout>
#include <QUrl>
#include <QSettings>
#include <QDesktopServices>
#include <QProcess>
#include <QStandardPaths>
#include <QToolBar>
#include <QApplication>
#include <QProgressBar>
#include <QPalette>
#include <QScrollBar>
#include <algorithm>
#include <tuple>

#include "gallery_empty_state.h"
#include "main_window.h"
#include "open_dialog.h"
#include "tooltip_text.h"
#include "image_loader.h"
#include "image_workers.h"
#include "image_pipeline.h"
#include "common_types.h"
#include "waterfall_view.h"
#include "waterfall_scene.h"
#include "waterfall_item.h"
#include "image_viewer_window.h"
#include "file_scanner.h"
#include "window_title_bar.h"
#include "shortcut_dialog.h"
#include "file_size_text.h"
#include "shared_preferences.h"

namespace
{
constexpr int kRecentShortcutCount = 9;

QString first_dropped_path(const QList<QUrl>& urls)
{
    for (const QUrl& url : urls)
    {
        if (!url.isLocalFile()) { continue; }
        const QFileInfo target(url.toLocalFile());
        if (target.isDir() || target.isFile()) { return target.filePath(); }
    }
    return {};
}

// 与缩略图目录同级。其他平台没有可靠的文件标识，不保存尺寸记录。
QString image_size_store_path()
{
#ifdef Q_OS_UNIX
    const QString cache = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation);
    if (cache.isEmpty()) { return {}; }
#ifdef Q_OS_MACOS
    return cache + "/io.github.gyl30.imageviewer-rs/image-sizes.bin";
#else
    return cache + "/imageviewer-rs/image-sizes.bin";
#endif
#else
    return {};
#endif
}
}

QString file_manager_uri(const QString& path)
{
    // dbus-send 用逗号分隔数组元素，而逗号在 URI 中合法，编码时不会自动转义。
    return QString::fromLatin1(QUrl::fromLocalFile(path).toEncoded(QUrl::FullyEncoded)).replace(',', "%2C");
}

main_window::main_window(QWidget* parent) : QMainWindow(parent)
{
    setup_ui();
    setup_worker();
    setup_scanner();
    setup_connections();
    last_open_dir_ = QDir::homePath();
    load_settings();
    watch_system_theme(this, [this](bool dark)
    {
        if (auto theme = system_theme_changed(dark)) { set_theme(*theme); }
    });
}

main_window::~main_window()
{
    selection_task_.cancel();
    if (image_loader_ != nullptr)
    {
        image_loader_->stop();
    }
    if (scene_ != nullptr)
    {
        scene_->disconnect(this);
    }
    if (worker_thread_ != nullptr)
    {
        worker_thread_->quit();
        worker_thread_->wait();
    }

    if (file_scanner_ != nullptr)
    {
        file_scanner_->stop_scan();
    }
    if (scan_thread_ != nullptr)
    {
        // 排在已提交的清空请求之后退出，避免丢失清空。
        QMetaObject::invokeMethod(file_scanner_, [thread = scan_thread_]() { thread->quit(); }, Qt::QueuedConnection);
        scan_thread_->wait();
    }
}

QMenu* main_window::create_gallery_menu()
{
    auto* menu = new QMenu(this);
    menu->setObjectName("gallery_context");
    auto* open = addAction("打开", this, [this]()
    {
        open_dialog dialog(last_open_dir_, this);
        if (dialog.exec() == QDialog::Accepted) { open_path(dialog.selected_path()); }
    });
    open->setObjectName("gallery_open");
    open->setShortcuts({QKeySequence::Open, QKeySequence("Ctrl+Shift+O")});
    menu->addAction(open);
    auto* recent = menu->addMenu("最近");
    recent->setObjectName("recent_menu");
    recent->setToolTipsVisible(true);
    connect(recent, &QMenu::aboutToShow, this, [this, recent]() { populate_recent_menu(*recent); });
    addAction("最近", QKeySequence("Ctrl+Alt+O"), this, [this, recent]()
    {
        recent->exec(view_->viewport()->mapToGlobal(QPoint(8, 8)));
    });
    for (int index = 0; index < kRecentShortcutCount; ++index)
    {
        addAction(QString(), QKeySequence(QString("Alt+%1").arg(index + 1)), this, [this, index]()
        {
            const QStringList paths = refresh_recent_paths();
            if (index < paths.size()) { open_path(paths.at(index)); }
        });
    }
    menu->addSeparator();
    menu->addMenu(scene_->create_sort_menu(menu));
    menu->addMenu(create_theme_menu(menu, [this](app_theme theme) { set_theme(theme); }));
    menu->addSeparator();

    menu->addAction("清空缓存", scene_, &waterfall_scene::request_clear_thumbnail_cache);
    simplify_menu_labels(*menu);
    return menu;
}

void main_window::setup_ui()
{
    setWindowTitle("ImageViewer");
    scene_ = new waterfall_scene(this);
    install_shortcuts(this, shortcut_window::gallery);
    auto* gallery_menu = create_gallery_menu();
    connect(scene_, &waterfall_scene::gallery_menu_requested, gallery_menu, [gallery_menu](const QPoint& pos)
    {
        gallery_menu->exec(pos);
    });

    auto* toolbar = new QToolBar("浏览", this);
    toolbar->setObjectName("browse_toolbar");
    toolbar->setMovable(false);
    toolbar->setFloatable(false);
    auto* title = new QLabel(windowTitle(), toolbar);
    title->setObjectName("gallery_title");
    title->setMargin(6);
    title->setAttribute(Qt::WA_TransparentForMouseEvents);
    title->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    toolbar->addWidget(title);

    auto* copy = toolbar->addAction(toolbar_icon(":/icons/copy-path.svg"), "复制图片路径", this,
                                    [this]() { scene_->copy_path(scene_->selected_path()); });
    copy->setObjectName("gallery_copy_path");
    copy->setToolTip("复制图片路径（Ctrl+C）");
    toolbar->widgetForAction(copy)->setAccessibleName(copy->text());
    copy->setVisible(false);
    connect(scene_, &QGraphicsScene::selectionChanged, this, [this, copy]()
    {
        copy->setVisible(!scene_->selected_path().isEmpty());
    });

    view_ = new waterfall_view(this);
    view_->setFrameShape(QFrame::NoFrame);
    view_->setScene(scene_);
    // 拖放由主窗口处理，图库视图不能拦截。
    view_->setAcceptDrops(false);
    empty_state_ = new gallery_empty_state(view_->viewport());
    auto* viewport_layout = new QVBoxLayout(view_->viewport());
    viewport_layout->addWidget(empty_state_, 0, Qt::AlignCenter);
    auto* open_selected_action = view_->addAction("打开所选图片", this, [this]()
    {
        const QString path = scene_->selected_path();
        if (!path.isEmpty()) { on_image_double_clicked(path); }
    });
    open_selected_action->setShortcuts({QKeySequence(Qt::Key_Return), QKeySequence(Qt::Key_Enter), QKeySequence(Qt::Key_Space)});
    open_selected_action->setShortcutContext(Qt::WidgetWithChildrenShortcut);
    open_selected_action->setEnabled(false);
    connect(scene_, &QGraphicsScene::selectionChanged, this,
            [this, open_selected_action]() { open_selected_action->setEnabled(!scene_->selectedItems().isEmpty()); });

    auto add_gallery_action = [this](const QKeySequence& shortcut, const char* name, auto callback)
    {
        auto* action = view_->addAction(QString(), shortcut, view_, callback);
        action->setObjectName(name);
        action->setShortcutContext(Qt::WidgetWithChildrenShortcut);
    };
    const auto scroll = [this](QAbstractSlider::SliderAction action)
    {
        return [this, action]() { view_->verticalScrollBar()->triggerAction(action); };
    };
    add_gallery_action(QKeySequence(Qt::Key_J), "vim_scroll_down", scroll(QAbstractSlider::SliderSingleStepAdd));
    add_gallery_action(QKeySequence(Qt::Key_K), "vim_scroll_up", scroll(QAbstractSlider::SliderSingleStepSub));
    add_gallery_action(QKeySequence(Qt::Key_G), "vim_scroll_top", scroll(QAbstractSlider::SliderToMinimum));
    add_gallery_action(QKeySequence("Shift+G"), "vim_scroll_bottom", scroll(QAbstractSlider::SliderToMaximum));

    using direction = waterfall_scene::direction;
    const std::initializer_list<std::tuple<Qt::Key, const char*, direction>> selection_keys = {
        {Qt::Key_Left, "select_left", direction::left},   {Qt::Key_Right, "select_right", direction::right},
        {Qt::Key_Up, "select_up", direction::up},         {Qt::Key_Down, "select_down", direction::down},
        {Qt::Key_Home, "select_first", direction::first}, {Qt::Key_End, "select_last", direction::last}};
    for (const auto& [key, name, towards] : selection_keys)
    {
        add_gallery_action(QKeySequence(key), name, [this, target = towards]() { scene_->select_neighbor(target); });
    }
    add_gallery_action(QKeySequence("Ctrl+C"), "copy_selected", [this]() { scene_->copy_path(scene_->selected_path()); });
    add_gallery_action(QKeySequence(Qt::Key_Delete), "trash_selected", [this]()
    {
        const QString path = scene_->selected_path();
        if (!path.isEmpty())
        {
            on_move_path_to_trash(path);
        }
    });

    setCentralWidget(view_);
    setAcceptDrops(true);

    status_label_ = new QLabel("按 Ctrl+O 打开图片或文件夹", this);
    status_label_->setObjectName("status_message");
    status_label_->setTextFormat(Qt::PlainText);
    status_label_->setAlignment(Qt::AlignLeft | Qt::AlignVCenter);
    status_label_->setMargin(0);
    statusBar()->addWidget(status_label_);
    scan_progress_ = new QProgressBar(this);
    scan_progress_->setObjectName("scan_progress");
    scan_progress_->setMaximumWidth(160);
    scan_progress_->setFixedHeight(8);
    scan_progress_->setTextVisible(false);
    scan_progress_->hide();
    statusBar()->addPermanentWidget(scan_progress_);

    info_label_ = new QLabel(this);
    info_label_->setObjectName("status_info");
    info_label_->setTextFormat(Qt::PlainText);
    info_label_->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    info_label_->setMargin(0);
    statusBar()->addPermanentWidget(info_label_);
    setMenuWidget(new window_title_bar(this, toolbar, gallery_menu));
}

void main_window::setup_worker()
{
    worker_thread_ = new QThread(this);
    pipeline_ = std::make_shared<image_pipeline>();
    image_loader_ = new image_loader(nullptr, pipeline_);
    image_loader_->moveToThread(worker_thread_);
    connect(worker_thread_, &QThread::finished, image_loader_, &QObject::deleteLater);
    worker_thread_->start();
}

void main_window::setup_scanner()
{
    scan_thread_ = new QThread(this);
    file_scanner_ = new file_scanner(image_size_store_path(), nullptr, pipeline_);

    file_scanner_->moveToThread(scan_thread_);

    connect(scan_thread_, &QThread::finished, file_scanner_, &QObject::deleteLater);

    connect(this, &main_window::request_start_scan, file_scanner_, &file_scanner::start_scan);
    connect(file_scanner_, &file_scanner::scan_prepared, this, [this](qsizetype count, int session)
    {
        if (session == current_scan_session_id_)
        {
            scene_->reserve_images(count);
            scan_progress_->setRange(0, std::max<qsizetype>(1, count));
        }
    });
    connect(file_scanner_, &file_scanner::scan_failed, this, [this](const QString& message, int session)
    {
        if (session != current_scan_session_id_)
        {
            return;
        }
        is_scanning_ = false;
        scan_progress_->hide();
        status_label_->setText(message);
        empty_state_->show_failure(message);
    });
    connect(file_scanner_, &file_scanner::images_scanned_batch, this, &main_window::on_scan_batch_received);
    connect(file_scanner_, &file_scanner::scan_finished, this, &main_window::on_scan_all_finished);

    scan_thread_->start();
}

void main_window::setup_connections()
{
    connect(scene_, &waterfall_scene::request_load_batch, image_loader_, &image_loader::request_thumbnails, Qt::DirectConnection);
    connect(scene_, &waterfall_scene::request_cancel_batch, image_loader_, &image_loader::cancel_thumbnails, Qt::DirectConnection);
    connect(scene_, &waterfall_scene::request_prioritize_batch, image_loader_, &image_loader::prioritize_thumbnails, Qt::DirectConnection);
    connect(scene_, &waterfall_scene::request_cancel_all, image_loader_, &image_loader::clear_all, Qt::DirectConnection);
    connect(image_loader_, &image_loader::thumbnail_preview, scene_, &waterfall_scene::on_preview, Qt::QueuedConnection);
    connect(image_loader_, &image_loader::thumbnail_loaded, scene_, &waterfall_scene::on_image_loaded, Qt::QueuedConnection);

    connect(view_, &waterfall_view::view_resized, this, [this](int width) { scene_->layout_models(width); });

    connect(scene_, &waterfall_scene::image_double_clicked, this, &main_window::on_image_double_clicked);
    connect(scene_, &waterfall_scene::request_reveal_path, this, &main_window::on_reveal_path);
    connect(scene_, &waterfall_scene::request_move_to_trash, this, &main_window::on_move_path_to_trash);
    connect(scene_, &waterfall_scene::request_clear_thumbnail_cache, image_loader_, &image_loader::clear_cache);
    connect(scene_, &waterfall_scene::request_clear_thumbnail_cache, file_scanner_, &file_scanner::clear_known_sizes, Qt::QueuedConnection);
    connect(scene_, &waterfall_scene::request_sort, this, [this](int mode, bool descending)
    {
        const auto new_mode = static_cast<scan_sort_mode>(mode);
        if (new_mode == current_sort_mode_ && descending == sort_descending_)
        {
            return;
        }
        current_sort_mode_ = new_mode;
        sort_descending_ = descending;
        scene_->set_sort_state(mode, descending);
        if (!current_root_path_.isEmpty())
        {
            open_folder(current_root_path_, false);
        }
    });
    connect(scene_,
            &waterfall_scene::request_clear_thumbnail_cache,
            this,
            [this]()
            {
                selection_timer_.stop();
                selection_task_.cancel();
                statusBar()->showMessage("已清空缓存", 3000);
            });
    connect(scene_, &waterfall_scene::path_copied, this, [this]() { statusBar()->showMessage("已复制图片路径", 2000); });
    selection_timer_.setSingleShot(true);
    connect(&selection_timer_, &QTimer::timeout, this, [this]()
    {
        if (!isVisible() || isMinimized() || (viewer_window_ && viewer_window_->isVisible())) { return; }
        prepare_selected_preview(scene_->selected_path());
    });
    connect(scene_, &QGraphicsScene::selectionChanged, this, &main_window::on_selection_changed);
}

void main_window::load_settings()
{
    QSettings settings("gyl30", "ImageViewer");

    restoreGeometry(settings.value("main_window/geometry").toByteArray());
    apply_app_theme();
    view_->setBackgroundBrush(QApplication::palette().base());

    recent_folder_paths_ = settings.value("main_window/recent_folder_paths").toStringList();
    recent_image_paths_ = settings.value("main_window/recent_image_paths").toStringList();
    refresh_recent_paths();

    const int sort_mode = settings.value("main_window/sort_mode", static_cast<int>(scan_sort_mode::file_name)).toInt();
    current_sort_mode_ = sort_mode == static_cast<int>(scan_sort_mode::modified_time) ||
                         sort_mode == static_cast<int>(scan_sort_mode::file_size)
                             ? static_cast<scan_sort_mode>(sort_mode)
                             : scan_sort_mode::file_name;
    sort_descending_ = settings.value("main_window/sort_descending", false).toBool();
    scene_->set_sort_state(static_cast<int>(current_sort_mode_), sort_descending_);

    QString saved_dir = settings.value("main_window/last_open_dir", QDir::homePath()).toString();
    if (QFileInfo(saved_dir).isDir())
    {
        last_open_dir_ = saved_dir;
    }

    if (!isVisible() && !settings.contains("main_window/geometry"))
    {
        resize(1024, 768);
    }
}

void main_window::save_settings() const
{
    QSettings settings("gyl30", "ImageViewer");
    if (current_theme() == app_theme::light && !settings.contains("main_window/dark_theme"))
    {
        settings.setValue("main_window/dark_theme", false);
    }
    settings.setValue("main_window/geometry", saveGeometry());
    settings.setValue("main_window/recent_folder_paths", recent_folder_paths_);
    settings.setValue("main_window/recent_image_paths", recent_image_paths_);
    settings.setValue("main_window/last_open_dir", last_open_dir_);
    settings.setValue("main_window/sort_mode", static_cast<int>(current_sort_mode_));
    settings.setValue("main_window/sort_descending", sort_descending_);
}

QStringList main_window::refresh_recent_paths()
{
    prune_recent_paths(recent_folder_paths_, true);
    prune_recent_paths(recent_image_paths_, false);
    return recent_folder_paths_ + recent_image_paths_;
}

void main_window::open_path(const QString& path, bool add_to_recent)
{
    const QFileInfo file_info(path);
    if (file_info.isFile())
    {
        last_open_dir_ = file_info.absolutePath();
        if (add_to_recent)
        {
            add_recent_path(path);
        }
        on_image_double_clicked(path);
        return;
    }

    open_folder(path, add_to_recent);
}

void main_window::open_folder(const QString& path, bool add_to_recent)
{
    if (!QFileInfo(path).isDir())
    {
        statusBar()->showMessage("路径不存在，请检查后重试", 4000);
        return;
    }

    last_open_dir_ = path;
    current_root_path_ = path;

    current_scan_session_id_ = file_scanner_->stop_scan();

    scene_->clear_items();
    empty_state_->show_scanning();
    total_count_ = 0;
    trashed_before_listed_.clear();
    scan_duration_ = 0;
    info_label_->clear();

    is_scanning_ = true;
    scan_progress_->setRange(0, 0);
    scan_progress_->show();
    update_status_bar();

    if (add_to_recent)
    {
        add_recent_path(path);
    }

    emit request_start_scan(path, current_scan_session_id_, static_cast<int>(current_sort_mode_), sort_descending_);
    view_->setFocus(Qt::OtherFocusReason);
}

void main_window::add_recent_path(const QString& path)
{
    auto& recent = QFileInfo(path).isDir() ? recent_folder_paths_ : recent_image_paths_;
    recent.removeAll(path);
    recent.prepend(path);
    if (recent.size() > kMaxRecentPaths) { recent.resize(kMaxRecentPaths); }
}

void main_window::populate_recent_menu(QMenu& menu)
{
    menu.clear();
    const QStringList paths = refresh_recent_paths();
    for (qsizetype index = 0; index < paths.size(); ++index)
    {
        const QString& path = paths[index];
        const QFileInfo info(path);
        const QString name = info.fileName().isEmpty() ? info.absoluteFilePath() : info.fileName();
        QString label = menu.fontMetrics().elidedText(name, Qt::ElideMiddle, 320);
        label.replace('&', "&&");
        if (index < kRecentShortcutCount)
        {
            label = QString("&%1 %2").arg(index + 1).arg(label);
        }
        auto* action = menu.addAction(label);
        action->setData(path);
        action->setToolTip(path);
        if (index < kRecentShortcutCount)
        {
            action->setShortcut(QKeySequence(QString("Alt+%1").arg(index + 1)));
            action->setShortcutVisibleInContextMenu(false);
        }
        connect(action, &QAction::triggered, this, [this, path]() { open_path(path, true); });
    }

    if (menu.isEmpty())
    {
        QAction* empty_action = menu.addAction("暂无最近记录");
        empty_action->setEnabled(false);
    }
}

void main_window::show_image_viewer(const QStringList& image_list, qsizetype index, int scan_session_id)
{
    viewer_scan_session_id_ = scan_session_id;
    if (viewer_window_ == nullptr)
    {
        viewer_window_ = new image_viewer_window(this, [this](const QString& path, qsizetype index, image_version version)
        {
            return scene_->thumbnail_for(path, index, version);
        }, worker_thread_, pipeline_);
        connect(scene_, &waterfall_scene::request_clear_thumbnail_cache, viewer_window_, &image_viewer_window::clear_preview_cache);
        connect(viewer_window_,
                &image_viewer_window::current_image_changed,
                this,
                [this](const QString& path)
                {
                    if (scene_ != nullptr) { scene_->focus_path(path, viewer_window_->current_image_index()); }
                });
        connect(viewer_window_, &image_viewer_window::request_theme, this, &main_window::set_theme);
        connect(viewer_window_, &image_viewer_window::request_move_to_trash, this, &main_window::on_move_path_to_trash);
        connect(viewer_window_, &image_viewer_window::request_reveal_path, this, &main_window::on_reveal_path);
    }

    viewer_window_->open_from_list(image_list, index);

    if (viewer_window_->isMinimized())
    {
        // 只取消最小化，保留原来的全屏或最大化状态。
        viewer_window_->setWindowState(viewer_window_->windowState() & ~Qt::WindowMinimized);
    }
    viewer_window_->show();
    viewer_window_->raise();
    viewer_window_->activateWindow();
}

void main_window::on_scan_batch_received(const QList<image_meta>& batch, int session_id)
{
    if (session_id != current_scan_session_id_)
    {
        return;
    }

    // 批次排队期间，其中的图片可能已被移到回收站。
    auto images = batch;
    if (!trashed_before_listed_.isEmpty())
    {
        images.removeIf([this](const image_meta& image) { return trashed_before_listed_.contains(image.path); });
    }

    scene_->add_images(images);
    total_count_ += static_cast<int>(images.size());
    empty_state_->setVisible(total_count_ == 0);
    if (viewer_window_ != nullptr && viewer_scan_session_id_ == session_id)
    {
        viewer_window_->append_images(scene_->get_all_paths().last(images.size()));
    }
    scan_progress_->setValue(total_count_);
    scene_->layout_models(view_->viewport()->width());
    update_status_bar();
}

void main_window::on_scan_all_finished(int /*total*/, qint64 duration, int session_id)
{
    if (session_id != current_scan_session_id_)
    {
        return;
    }

    scan_duration_ = duration;
    is_scanning_ = false;
    scan_progress_->hide();
    // 扫描器的总数可能包含已删除的图片，以逐批累计的数量为准。
    if (total_count_ == 0)
    {
        empty_state_->show_no_images();
    }
    scene_->layout_models(view_->viewport()->width());
    update_status_bar();
}

void main_window::update_status_bar()
{
    const QString folder = QDir(current_root_path_).dirName();
    const QString context = current_root_path_.isEmpty() ? QString() :
        status_label_->fontMetrics().elidedText(folder, Qt::ElideMiddle, 160) + " · ";
    status_label_->setToolTip(literal_tooltip(is_scanning_ || current_root_path_.isEmpty() ? folder :
        QString("%1\n扫描耗时 %2 秒").arg(folder, QString::number(scan_duration_ / 1000.0, 'f', 2))));
    if (is_scanning_)
    {
        status_label_->setText(context + QString("正在读取图片信息… %1 张").arg(total_count_));
        return;
    }
    status_label_->setText(context + (total_count_ == 0 ? "此文件夹没有可读取的图片" :
        QString("%1 张图片").arg(total_count_)));
}

void main_window::on_selection_changed()
{
    selection_timer_.stop();
    selection_task_.cancel();
    QList<QGraphicsItem*> items = scene_->selectedItems();

    if (items.isEmpty())
    {
        info_label_->clear();
        return;
    }

    auto* item = dynamic_cast<waterfall_item*>(items.first());
    if (item == nullptr)
    {
        return;
    }

    QFileInfo file_info(item->get_path());
    QString file_name = file_info.fileName();
    QSize img_size = item->get_original_size();
    const auto file_bytes = file_info.size();
    if (image_pipeline::can_prepare(img_size, file_bytes))
    {
        selection_timer_.start(100);
    }

    // 一次替换全部占位符，避免文件名中的 %2 等被当成占位符。
    info_label_->setText(QString("%1 | %2x%3 | %4")
                             .arg(file_name,
                                  QString::number(img_size.width()),
                                  QString::number(img_size.height()),
                                  file_size_text(file_bytes)));
}

void main_window::prepare_selected_preview(const QString& path)
{
    if (path.isEmpty()) { return; }
    selection_timer_.stop();
    selection_task_ = QtConcurrent::run(image_workers(), [pipeline = pipeline_, path](QPromise<void>& task)
    {
        pipeline->prepare_selection(path, [&task] { return task.isCanceled(); });
    });
}

void main_window::on_image_double_clicked(const QString& path)
{
    // 用户已明确打开选中项，无需等待防抖计时。窗口创建与底图解码可以并行。
    if (selection_timer_.isActive() && scene_->selected_path() == path) { prepare_selected_preview(path); }
    const auto index = scene_->index_of_path(path, scene_->selected_index());
    if (index >= 0) { show_image_viewer(scene_->get_all_paths(), index, current_scan_session_id_); }
    else { show_image_viewer({path}, 0); }
}

void main_window::on_reveal_path(const QString& path)
{
    QFileInfo file_info(path);
    if (!file_info.exists())
    {
        return;
    }

    const auto target = QUrl::fromLocalFile(file_info.isDir() ? file_info.absoluteFilePath() : file_info.absolutePath());
#if defined(Q_OS_WIN)
    if (QProcess::startDetached("explorer.exe", {"/select,", QDir::toNativeSeparators(file_info.absoluteFilePath())}))
    {
        return;
    }
#else
    if (file_info.isFile())
    {
        auto* process = new QProcess(this);
        auto finish = [process, target](bool success)
        {
            process->deleteLater();
            if (!success) { QDesktopServices::openUrl(target); }
        };
        connect(process, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError error)
        {
            if (error == QProcess::FailedToStart) { finish(false); }
        });
        connect(process, &QProcess::finished, this, [finish](int code, QProcess::ExitStatus status)
        {
            finish(status == QProcess::NormalExit && code == 0);
        });
#ifdef Q_OS_MACOS
        process->start("open", {"-R", file_info.absoluteFilePath()});
#else
        process->start("dbus-send",
                       {"--session",
                        "--print-reply",
                        "--reply-timeout=2000",
                        "--dest=org.freedesktop.FileManager1",
                        "/org/freedesktop/FileManager1",
                        "org.freedesktop.FileManager1.ShowItems",
                        "array:string:" + file_manager_uri(file_info.absoluteFilePath()),
                        "string:"});
#endif
        return;
    }
#endif
    QDesktopServices::openUrl(target);
}

void main_window::on_move_path_to_trash(const QString& path)
{
    QFileInfo file_info(path);
    // 对话框归属发起操作的窗口，避免被全屏预览挡住。
    // isActiveWindow() 对共享激活状态的子窗口也返回真，这里要区分两个窗口。
    QWidget* owner = this;
    if (viewer_window_ != nullptr && QApplication::activeWindow() == viewer_window_)
    {
        owner = viewer_window_;
    }
    QMessageBox confirm(QMessageBox::Question,
                        "移到回收站",
                        QString("确认将 \"%1\" 移到回收站吗？").arg(file_info.fileName()),
                        QMessageBox::Yes | QMessageBox::No,
                        owner);
    // 文件名可能像 HTML，必须按原文显示。
    confirm.setTextFormat(Qt::PlainText);
    confirm.setDefaultButton(QMessageBox::No);
    confirm.button(QMessageBox::Yes)->setText("移到回收站");
    confirm.button(QMessageBox::No)->setText("取消");
    if (confirm.exec() != QMessageBox::Yes)
    {
        return;
    }

#ifdef Q_OS_LINUX
    // Qt 的回收站实现要求 XDG 数据根已存在。
    const QString data_home = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation);
    QDir().mkpath(QFileInfo(data_home).absolutePath());
    QDir().mkdir(data_home, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
#endif
    if (!QFileInfo(path).isFile() || !QFile::moveToTrash(path))
    {
        QMessageBox failure(QMessageBox::Warning,
                            "移到回收站失败",
                            QString("无法将 \"%1\" 移到回收站。").arg(file_info.fileName()),
                            QMessageBox::Ok,
                            owner);
        failure.setTextFormat(Qt::PlainText);
        failure.button(QMessageBox::Ok)->setText("确定");
        failure.exec();
        return;
    }

    recent_image_paths_.removeAll(path);

    if (viewer_window_ != nullptr)
    {
        viewer_window_->remove_image_path(path);
    }

    const bool was_selected = scene_->selected_path() == path;
    const auto index = scene_->remove_image(path);
    if (!index)
    {
        if (is_scanning_)
        {
            trashed_before_listed_.insert(path);
        }
        return;
    }

    if (was_selected)
    {
        // 选中补位的图片，可以连续按 Delete 整理。
        scene_->select_nearby(std::min(*index, static_cast<int>(scene_->get_all_paths().size()) - 1));
    }

    --total_count_;
    if (total_count_ == 0 && !is_scanning_)
    {
        empty_state_->show_no_images();
    }
    update_status_bar();
}

void main_window::closeEvent(QCloseEvent* event)
{
    selection_timer_.stop();
    selection_task_.cancel();
    if (viewer_window_ != nullptr)
    {
        viewer_window_->close();
    }
    save_settings();
    QMainWindow::closeEvent(event);
}

void main_window::set_theme(app_theme theme)
{
    apply_app_theme(theme);
    for (auto* view : findChildren<QGraphicsView*>())
    {
        view->setBackgroundBrush(QApplication::palette().base());
    }
    scene_->update();
}

void main_window::dragEnterEvent(QDragEnterEvent* event)
{
    if (!first_dropped_path(event->mimeData()->urls()).isEmpty())
    {
        event->acceptProposedAction();
        return;
    }
    QMainWindow::dragEnterEvent(event);
}

void main_window::dropEvent(QDropEvent* event)
{
    const QString path = first_dropped_path(event->mimeData()->urls());
    if (!path.isEmpty())
    {
        open_path(path);
        event->acceptProposedAction();
        return;
    }
    QMainWindow::dropEvent(event);
}
