#include <QTimer>
#include <QDebug>
#include <QAction>
#include <QKeySequence>
#include <QFileDialog>
#include <QDirIterator>
#include <QDir>
#include <QImageReader>
#include <QStatusBar>
#include <QCoreApplication>
#include <QResizeEvent>
#include <QFileInfo>
#include <QFile>
#include <QFontMetrics>
#include <QMenu>
#include <QMimeData>
#include <QMessageBox>
#include <QPushButton>
#include <QVBoxLayout>
#include <QUrl>
#include <QSettings>
#include <QDesktopServices>
#include <QProcess>
#include <QStandardPaths>
#include <QToolBar>
#include <QApplication>
#include <QProgressBar>
#include <QStyle>
#include <QPalette>
#include <QSignalBlocker>
#include <QToolButton>
#include <QScrollBar>
#include <algorithm>
#include <iterator>
#include <tuple>

#include "app_theme.h"
#include "gallery_empty_state.h"
#include "main_window.h"
#include "tooltip_text.h"
#include "image_loader.h"
#include "common_types.h"
#include "waterfall_view.h"
#include "waterfall_scene.h"
#include "waterfall_item.h"
#include "image_viewer_window.h"
#include "file_scanner.h"
#include "window_title_bar.h"
#include "shortcut_dialog.h"
#include "file_size_text.h"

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
}

main_window::~main_window()
{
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
        scan_thread_->quit();
        scan_thread_->wait();
    }
}

void main_window::setup_ui()
{
    setWindowTitle("ImageViewer");
    auto* act_open = addAction("打开", QKeySequence::Open, this, &main_window::on_add_folder);
    act_open->setToolTip(QString());
    auto* act_open_file = addAction("打开图片", QKeySequence("Ctrl+Shift+O"), this, [this]()
    {
        QStringList patterns;
        const auto formats = QImageReader::supportedImageFormats();
        for (const auto& format : formats)
        {
            patterns.append("*." + QString::fromLatin1(format));
        }
        if (formats.contains("ppm") && !formats.contains("pnm")) { patterns.append("*.pnm"); }
        if (!formats.contains("pam")) { patterns.append("*.pam"); }
        const QString path = QFileDialog::getOpenFileName(
            this, "打开图片", last_open_dir_, QString("图片 (%1)").arg(patterns.join(' ')));
        if (!path.isEmpty())
        {
            open_path(path, true);
        }
    });
    act_open_file->setObjectName("open_image");
    auto* act_open_recent = addAction("最近", QKeySequence("Ctrl+Alt+O"));
    act_open_recent->setToolTip(QString());
    for (int index = 0; index < kRecentShortcutCount; ++index)
    {
        addAction(QString(), QKeySequence(QString("Alt+%1").arg(index + 1)), this, [this, index]()
        {
            const QStringList paths = refresh_recent_paths();
            if (index < paths.size()) { open_path(paths.at(index)); }
        });
    }
    auto* act_shortcuts = addAction("?", QKeySequence(Qt::Key_F1), this, [this]()
    {
        const QList<shortcut_entry> gallery_shortcuts = {
            {"图库", "打开文件夹", "Ctrl+O"},
            {"图库", "打开图片（快捷键）", "Ctrl+Shift+O"},
            {"图库", "最近打开", "Ctrl+Alt+O"},
            {"图库", "打开所选图片", "Enter / Space"},
            {"图库", "选择相邻图片", "↑ / ↓ / ← / →"},
            {"图库", "选择首张 / 末张", "Home / End"},
            {"图库", "移到回收站", "Delete"},
            {"图库", "向上 / 向下滚动", "K / J"},
            {"图库", "滚动到顶部 / 底部", "G / Shift+G"},
            {"图库", "打开最近列表中的项目", "Alt+1…9"}};
        show_shortcuts_dialog(this, gallery_shortcuts + preview_shortcuts() + common_shortcuts());
    });
    act_shortcuts->setObjectName("show_shortcuts");
    act_shortcuts->setToolTip(QString());

    auto* toolbar = new QToolBar("浏览", this);
    toolbar->setObjectName("browse_toolbar");
    toolbar->setMovable(false);
    toolbar->setFloatable(false);
    toolbar->addAction(act_open);
    toolbar->widgetForAction(act_open)->setAccessibleName("打开");
    toolbar->widgetForAction(act_open)->setToolTip(QString());
    toolbar->addAction(act_open_recent);
    auto* recent_button = toolbar->widgetForAction(act_open_recent);
    recent_button->setObjectName("recent_files");
    recent_button->setAccessibleName("最近");
    recent_button->setToolTip(QString());
    connect(act_open_recent, &QAction::triggered, this, [this, recent_button]()
    {
        show_recent_menu(recent_button->mapToGlobal(QPoint(0, recent_button->height())));
    });
    auto* spacer = new QWidget(toolbar);
    spacer->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    spacer->setAttribute(Qt::WA_TransparentForMouseEvents);
    toolbar->addWidget(spacer);

    toolbar->addAction(act_shortcuts);
    auto* shortcuts_button = qobject_cast<QToolButton*>(toolbar->widgetForAction(act_shortcuts));
    shortcuts_button->setObjectName("show_shortcuts");
    shortcuts_button->setAccessibleName("快捷键");
    shortcuts_button->setToolTip(QString());

    dark_theme_action_ = new QAction(this);
    dark_theme_action_->setObjectName("dark_theme");
    dark_theme_action_->setCheckable(true);
    dark_theme_action_->setToolTip(QString());
    connect(dark_theme_action_, &QAction::toggled, this, &main_window::set_dark_theme);
    toolbar->addAction(dark_theme_action_);
    if (auto* theme_button = qobject_cast<QToolButton*>(toolbar->widgetForAction(dark_theme_action_)))
    {
        theme_button->setObjectName("theme_toggle");
        theme_button->setAccessibleName("切换明暗主题");
        theme_button->setToolButtonStyle(Qt::ToolButtonIconOnly);
        theme_button->setToolTip(QString());
    }

    scene_ = new waterfall_scene(this);
    auto* more = new QToolButton(toolbar);
    more->setObjectName("more_menu");
    more->setAccessibleName("更多");
    more->setToolTip("更多");
    more->setIcon(toolbar_icon(":/icons/more.svg"));
    more->setPopupMode(QToolButton::InstantPopup);
    auto* menu = new QMenu(more);
    more->setMenu(menu);
    toolbar->addWidget(more);
    menu->addAction(act_open_file);
    scene_->add_sort_menu(*menu);
    menu->addAction("清理缩略图缓存", scene_, &waterfall_scene::request_clear_thumbnail_cache);
    menu->addSeparator();
    const auto file_action = [this, menu](const QString& label, auto invoke)
    {
        auto* action = menu->addAction(label);
        connect(menu, &QMenu::aboutToShow, this, [this, action]()
        {
            const QString path = scene_->selected_path();
            action->setData(path);
            action->setEnabled(!path.isEmpty());
        });
        connect(action, &QAction::triggered, this, [action, invoke]() { invoke(action->data().toString()); });
    };
    file_action("复制图片路径", [this](const QString& path) { scene_->copy_path(path); });
    file_action("在文件管理器中显示", [this](const QString& path) { on_reveal_path(path); });
    file_action("移到回收站", [this](const QString& path) { on_move_path_to_trash(path); });
    view_ = new waterfall_view(this);
    view_->setFrameShape(QFrame::NoFrame);
    view_->setScene(scene_);
    // 拖放由主窗口处理，图库视图不能拦截。
    view_->setAcceptDrops(false);
    empty_state_ = new gallery_empty_state(view_->viewport());
    auto* viewport_layout = new QVBoxLayout(view_->viewport());
    viewport_layout->addWidget(empty_state_, 0, Qt::AlignCenter);
    connect(empty_state_, &gallery_empty_state::open_requested, this, &main_window::on_add_folder);
    auto* open_selected_action = view_->addAction("打开所选图片", this, [this]()
    {
        const QString path = scene_->selected_path();
        if (!path.isEmpty()) { on_image_double_clicked(path); }
    });
    open_selected_action->setShortcuts({QKeySequence(Qt::Key_Return), QKeySequence(Qt::Key_Enter), QKeySequence(Qt::Key_Space)});
    open_selected_action->setShortcutContext(Qt::WidgetWithChildrenShortcut);
    // 没有选中图片时让出 Enter 和空格，供空状态的按钮使用。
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

    status_label_ = new QLabel("打开或拖入文件夹，开始浏览图片", this);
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
    setMenuWidget(new window_title_bar(this, toolbar));
    toolbar->setToolButtonStyle(Qt::ToolButtonTextOnly);
    for (auto* button : toolbar->findChildren<QToolButton*>())
    {
        button->setToolButtonStyle(Qt::ToolButtonTextOnly);
    }
    more->setToolButtonStyle(Qt::ToolButtonIconOnly);
    if (auto* theme_button = findChild<QToolButton*>("theme_toggle"))
    {
        theme_button->setToolButtonStyle(Qt::ToolButtonIconOnly);
    }
}

void main_window::setup_worker()
{
    worker_thread_ = new QThread(this);
    image_loader_ = new image_loader();
    image_loader_->moveToThread(worker_thread_);
    connect(worker_thread_, &QThread::finished, image_loader_, &QObject::deleteLater);
    worker_thread_->start();
}

void main_window::setup_scanner()
{
    scan_thread_ = new QThread(this);
    file_scanner_ = new file_scanner();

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
    connect(image_loader_, &image_loader::thumbnail_loaded, scene_, &waterfall_scene::on_image_loaded, Qt::QueuedConnection);

    connect(view_, &waterfall_view::view_resized, this, [this](int width) { scene_->layout_models(width); });

    connect(scene_, &waterfall_scene::image_double_clicked, this, &main_window::on_image_double_clicked);
    connect(scene_, &waterfall_scene::request_open_folder, this, &main_window::on_add_folder);
    connect(scene_, &waterfall_scene::request_open_recent, this, &main_window::on_open_recent_path);
    connect(scene_, &waterfall_scene::request_reveal_path, this, &main_window::on_reveal_path);
    connect(scene_, &waterfall_scene::request_move_to_trash, this, &main_window::on_move_path_to_trash);
    connect(scene_, &waterfall_scene::request_clear_thumbnail_cache, image_loader_, &image_loader::clear_cache);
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
                statusBar()->showMessage("已清理缩略图缓存", 3000);
            });
    connect(scene_, &waterfall_scene::path_copied, this, [this]() { statusBar()->showMessage("已复制图片路径", 2000); });
    connect(scene_, &QGraphicsScene::selectionChanged, this, &main_window::on_selection_changed);
}

void main_window::load_settings()
{
    QSettings settings("gyl30", "ImageViewer");

    restoreGeometry(settings.value("main_window/geometry").toByteArray());
    const bool dark = settings.value("main_window/dark_theme", QApplication::palette().base().color().lightness() < 128).toBool();
    const QSignalBlocker theme_signals(dark_theme_action_);
    dark_theme_action_->setChecked(dark);
    set_dark_theme(dark);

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
    if (QFileInfo::exists(saved_dir))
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
    settings.setValue("main_window/geometry", saveGeometry());
    settings.setValue("main_window/dark_theme", dark_theme_action_->isChecked());
    settings.setValue("main_window/recent_folder_paths", recent_folder_paths_);
    settings.setValue("main_window/recent_image_paths", recent_image_paths_);
    settings.setValue("main_window/last_open_dir", last_open_dir_);
    settings.setValue("main_window/sort_mode", static_cast<int>(current_sort_mode_));
    settings.setValue("main_window/sort_descending", sort_descending_);
}

QStringList main_window::refresh_recent_paths()
{
    recent_folder_paths_.removeIf([](const QString& path) { return !QFileInfo(path).isDir(); });
    recent_image_paths_.removeIf([](const QString& path) { return !QFileInfo(path).isFile(); });
    scene_->set_recent_paths(recent_folder_paths_, recent_image_paths_);
    return recent_folder_paths_ + recent_image_paths_;
}

void main_window::on_add_folder()
{
    QFileDialog dialog(this, "打开文件夹", last_open_dir_);
    dialog.setFileMode(QFileDialog::Directory);
    dialog.setOption(QFileDialog::DontUseNativeDialog, true);
    if (dialog.exec() == 0)
    {
        return;
    }
    QString dir_path = dialog.selectedFiles().first();
    if (dir_path.isEmpty())
    {
        return;
    }

    open_folder(dir_path, true);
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
        if (scene_->get_all_paths().contains(path))
        {
            on_image_double_clicked(path);
        }
        else
        {
            show_image_viewer(path, {path});
        }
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
    static constexpr qsizetype kMaxRecentPaths = 10;

    QStringList* recent_paths = QFileInfo(path).isDir() ? &recent_folder_paths_ : &recent_image_paths_;

    recent_paths->removeAll(path);
    recent_paths->prepend(path);

    while (recent_paths->size() > kMaxRecentPaths)
    {
        recent_paths->removeLast();
    }

    scene_->set_recent_paths(recent_folder_paths_, recent_image_paths_);
}

void main_window::show_recent_menu(const QPoint& global_pos)
{
    const QStringList paths = refresh_recent_paths();
    QMenu menu(this);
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
        if (index < kRecentShortcutCount)
        {
            action->setShortcut(QKeySequence(QString("Alt+%1").arg(index + 1)));
        }
        connect(action, &QAction::triggered, this, [this, path]() { open_path(path, true); });
    }

    if (menu.isEmpty())
    {
        QAction* empty_action = menu.addAction("暂无最近记录");
        empty_action->setEnabled(false);
    }

    menu.exec(global_pos);
}

void main_window::show_image_viewer(const QString& path, const QStringList& image_list, int scan_session_id)
{
    viewer_scan_session_id_ = scan_session_id;
    if (viewer_window_ == nullptr)
    {
        viewer_window_ = new image_viewer_window(this);
        connect(viewer_window_,
                &image_viewer_window::current_image_changed,
                this,
                [this](const QString& path)
                {
                    if (scene_ != nullptr) { scene_->focus_path(path, viewer_window_->current_image_index()); }
                });
        connect(viewer_window_, &image_viewer_window::request_theme_toggle, dark_theme_action_, &QAction::toggle);
        connect(viewer_window_, &image_viewer_window::request_move_to_trash, this, &main_window::on_move_path_to_trash);
        connect(viewer_window_, &image_viewer_window::request_reveal_path, this, &main_window::on_reveal_path);
    }

    viewer_window_->set_image_list(image_list);
    viewer_window_->set_image_path(path);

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
    QList<image_meta> images;
    std::copy_if(batch.cbegin(), batch.cend(), std::back_inserter(images),
                 [this](const image_meta& image) { return !trashed_before_listed_.contains(image.path); });

    scene_->add_images(images);
    total_count_ += static_cast<int>(images.size());
    empty_state_->setVisible(total_count_ == 0);
    if (viewer_window_ != nullptr && viewer_scan_session_id_ == session_id)
    {
        QStringList paths;
        std::transform(images.cbegin(), images.cend(), std::back_inserter(paths),
                       [](const image_meta& image) { return image.path; });
        viewer_window_->append_images(paths);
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

    // 一次替换全部占位符，避免文件名中的 %2 等被当成占位符。
    info_label_->setText(QString("%1 | %2x%3 | %4")
                             .arg(file_name,
                                  QString::number(img_size.width()),
                                  QString::number(img_size.height()),
                                  file_size_text(file_info.size())));
}

void main_window::on_image_double_clicked(const QString& path)
{
    show_image_viewer(path, scene_->get_all_paths(), current_scan_session_id_);
}

void main_window::on_open_recent_path(const QString& path)
{
    open_path(path, true);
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
    scene_->set_recent_paths(recent_folder_paths_, recent_image_paths_);

    if (viewer_window_ != nullptr)
    {
        viewer_window_->remove_image_path(path);
    }

    const bool was_selected = scene_->selected_path() == path;
    const int index = static_cast<int>(scene_->get_all_paths().indexOf(path));
    if (!scene_->remove_image(path))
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
        scene_->select_nearby(std::min(index, static_cast<int>(scene_->get_all_paths().size()) - 1));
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
    if (viewer_window_ != nullptr)
    {
        viewer_window_->close();
    }
    save_settings();
    QMainWindow::closeEvent(event);
}

void main_window::set_dark_theme(bool enabled)
{
    const QString theme_label = enabled ? "切换到浅色主题" : "切换到深色主题";
    dark_theme_action_->setIcon(toolbar_icon(enabled ? ":/icons/sun.svg" : ":/icons/theme.svg"));
    dark_theme_action_->setToolTip(QString());
    if (auto* theme_button = findChild<QToolButton*>("theme_toggle"))
    {
        theme_button->setAccessibleName(theme_label);
        theme_button->setToolTip(QString());
    }
    apply_app_theme(enabled);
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
