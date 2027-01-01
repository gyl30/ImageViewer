#include "test_main.h"

#include <QAbstractButton>
#include <QAction>
#include <QDesktopServices>
#include <QDialog>
#include <QLabel>
#include <QMessageBox>
#include <QScrollBar>
#include <QSemaphore>
#include <QStandardPaths>
#include <QRandomGenerator>
#include <QStatusBar>
#include <QTableWidget>
#include <QContextMenuEvent>
#include <QFileSystemModel>
#include <QListView>
#include <QLineEdit>
#include <QCheckBox>
#include <QDialogButtonBox>
#include "open_dialog.h"
#include <QMenu>
#include <QPushButton>
#include <QTimer>
#include <QUrl>
#include "file_scanner.h"
#include "file_size_text.h"
#include "image_viewer_window.h"
#include "tests/file_drop.h"
#include "main_window.h"
#include "pool_blocker.h"
#include "waterfall_item.h"
#include "waterfall_scene.h"
#include "waterfall_view.h"
#ifdef Q_OS_WIN
#include <qt_windows.h>
#endif

class window_test : public QObject
{
    Q_OBJECT

   signals:
    void opened_folder(const QUrl& url);

   private slots:
    void initTestCase();
    void init();
    void cleanup();
    void drop_folder_on_gallery();
    void sorting_rejects_replaced_folder();
    void recent_shortcuts_skip_missing_paths();
    void generated_recent_paths();
    void recent_menu_shows_ampersand();
    void preview_keeps_selected_photo_position();
    void trash_keeps_gallery_position();
    void trash_last_image_shows_empty_text();
    void empty_state_follows_gallery();
    void empty_state_opens_folder_with_keyboard();
    void image_picker_includes_installed_formats();
    void picker_browses_without_committing();
    void picker_accepts_current_or_selected_folder();
    void picker_filters_hidden_and_non_images();
    void picker_accepts_typed_paths();
    void empty_state_keeps_context_menu_and_drop();
    void scrollbar_handle_only_when_scrollable();
    void trash_confirmation_shows_literal_name();
    void trash_rejects_directory_replacing_image();
    void delete_key_trashes_and_selects_next();
    void trash_confirmation_belongs_to_preview();
    void trash_foreign_image_keeps_gallery();
    void trash_listed_image_while_scanning();
    void trash_queued_image_while_scanning();
    void reopened_preview_keeps_full_screen();
    void preview_uses_gallery_thumbnail_while_decoding();
    void preview_rejects_replaced_thumbnail_data();
    void preview_rejects_replaced_thumbnail();
    void preview_follows_running_scan();
    void preview_ignores_scan_data();
    void preview_ignores_scan();
    void selection_info_keeps_percent_sequences();
    void file_manager_uri_escapes_separators();
    void reveal_path_with_comma();
    void reveal_falls_back_to_parent_on_error();
    void shortcut_table_lists_preview_shortcuts();
    void clear_cache_forgets_saved_sizes();

   private:
    QString add_image(const QString& relative_path);
    void open_folder(const QString& path);
    int begin_manual_scan();
    void trash(const QString& path);
    [[nodiscard]] QString status_text() const;
    [[nodiscard]] QString empty_title() const;
    [[nodiscard]] QString preview_position() const;

    QTemporaryDir* directory_ = nullptr;
    main_window* window_ = nullptr;
};

void window_test::clear_cache_forgets_saved_sizes()
{
#ifndef Q_OS_LINUX
    QSKIP("缓存位置只在 Linux 上可由测试隔离");
#else
    add_image("a.png");
    QTest::qWait(2100);
    const auto store = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) +
                       "/imageviewer-rs/image-sizes.bin";
    open_folder(directory_->path());
    QTRY_VERIFY(QFileInfo::exists(store));
    emit window_->scene_->request_clear_thumbnail_cache();
    QTRY_VERIFY(!QFileInfo::exists(store));

    open_folder(directory_->path());
    QTRY_VERIFY(QFileInfo::exists(store));
    // 扫描线程正忙时清空、重新扫描并立即退出：已提交的清空仍要完成，被取消的扫描不能写回。
    QSemaphore busy;
    QMetaObject::invokeMethod(window_->file_scanner_, [&busy]()
    {
        busy.release();
        QThread::msleep(300);
    }, Qt::QueuedConnection);
    busy.acquire();
    emit window_->scene_->request_clear_thumbnail_cache();
    window_->open_path(directory_->path(), false);
    delete window_;
    window_ = nullptr;
    QVERIFY(!QFileInfo::exists(store));
#endif
}

void window_test::initTestCase()
{
    qRegisterMetaType<QList<image_meta>>();
}

void window_test::init()
{
    directory_ = new QTemporaryDir();
    QVERIFY(directory_->isValid());
    window_ = new main_window();
    window_->resize(1000, 700);
    window_->show();
    QVERIFY(QTest::qWaitForWindowExposed(window_));
}

void window_test::cleanup()
{
    delete window_;
    window_ = nullptr;
    delete directory_;
    directory_ = nullptr;
}

QString window_test::add_image(const QString& relative_path)
{
    const QString path = directory_->filePath(relative_path);
    QImage image(40, 30, QImage::Format_RGB32);
    image.fill(Qt::blue);
    if (!QDir().mkpath(QFileInfo(path).absolutePath()) || !image.save(path))
    {
        qFatal("无法创建测试图片 %s", qPrintable(path));
    }
    return path;
}

void window_test::open_folder(const QString& path)
{
    window_->open_path(path, false);
    QTRY_VERIFY(!window_->is_scanning_);
    QTRY_VERIFY(window_->scene_->focus_path(window_->scene_->get_all_paths().constFirst()));
}

// 停掉真实扫描器并手动投递批次，使“扫描进行中”可以稳定复现。
int window_test::begin_manual_scan()
{
    window_->open_path(directory_->path(), false);
    window_->current_scan_session_id_ = window_->file_scanner_->stop_scan();
    return window_->current_scan_session_id_;
}

void window_test::trash(const QString& path)
{
    QTimer confirm;
    confirm.setInterval(10);
    connect(&confirm, &QTimer::timeout, this, []()
    {
        auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget());
        if (box == nullptr)
        {
            return;
        }
        auto* yes = box->button(QMessageBox::Yes);
        (yes != nullptr ? yes : box->button(QMessageBox::Ok))->click();
    });
    confirm.start();
    emit window_->scene_->request_move_to_trash(path);
    QVERIFY(!QFileInfo::exists(path));
}

QString window_test::status_text() const
{
    return window_->findChild<QLabel*>("status_message")->text();
}

// 空状态当前显示的标题；图库有图片时为空。
QString window_test::empty_title() const
{
    const auto* title = window_->findChild<QLabel*>("empty_title");
    return title->isVisible() ? title->text() : QString();
}

QString window_test::preview_position() const
{
    return window_->viewer_window_->findChild<QLabel*>("preview_position")->text();
}

void window_test::drop_folder_on_gallery()
{
    const QString image = add_image("folder/a.png");
    QList<QUrl> urls{QUrl("data:,ignored"), QUrl::fromLocalFile(directory_->filePath("missing"))};
#ifdef Q_OS_UNIX
    urls.append(QUrl::fromLocalFile("/dev/null"));
#endif
    urls.append(QUrl::fromLocalFile(QFileInfo(image).absolutePath()));
    urls.append(QUrl::fromLocalFile(image));
    QVERIFY(send_file_drop(*window_->view_->viewport(), urls, {100, 100}));
    QTRY_COMPARE(window_->scene_->get_all_paths(), QStringList{image});
    QVERIFY(window_->viewer_window_ == nullptr);
}

void window_test::sorting_rejects_replaced_folder()
{
    const QString photo = add_image("album/photo.png");
    const QString album = directory_->filePath("album");
    open_folder(album);
    QVERIFY(QDir().rename(album, directory_->filePath("moved")));
    QVERIFY(QFile::copy(directory_->filePath("moved/photo.png"), album));

    emit window_->scene_->request_sort(1, !window_->sort_descending_);
    QVERIFY(window_->viewer_window_ == nullptr);
    QCOMPARE(window_->scene_->selected_path(), photo);
    QCOMPARE(window_->statusBar()->currentMessage(), QString("路径不存在，请检查后重试"));
}

void window_test::generated_recent_paths()
{
    QStringList folders, files;
    for (int i = 0; i < 13; ++i)
    {
        const auto path = add_image(QString("album-%1/photo.png").arg(i));
        files.append(path);
        folders.append(QFileInfo(path).absolutePath());
    }
    QRandomGenerator random(371);
    for (int iteration = 0; iteration < 256; ++iteration)
    {
        window_->recent_folder_paths_.clear();
        window_->recent_image_paths_.clear();
        QStringList expected;
        for (bool folder : {true, false})
        {
            auto& entries = folder ? window_->recent_folder_paths_ : window_->recent_image_paths_;
            const auto& valid = folder ? folders : files;
            const auto& wrong = folder ? files : folders;
            QStringList live;
            const auto count = random.bounded(60);
            for (int i = 0; i < count; ++i)
            {
                const int id = random.bounded(16);
                const auto path = valid.value(id, id == 13 ? wrong.first() : directory_->filePath("missing"));
                entries.append(path);
                if (id < 13 && !live.contains(path)) { live.append(path); }
            }
            expected += live.mid(0, 10);
        }
        QCOMPARE(window_->refresh_recent_paths(), expected);
        QCOMPARE(window_->refresh_recent_paths(), expected);
    }
}

void window_test::recent_shortcuts_skip_missing_paths()
{
    const QString single = add_image("single.png");
    const QString photo = add_image("album/photo.png");
    const QString missing = directory_->filePath("missing");
    QVERIFY(QDir().mkdir(missing));
    window_->open_path(single);
    window_->viewer_window_->close();
    window_->open_path(directory_->filePath("album"));
    window_->open_path(missing);
    QTRY_VERIFY(!window_->is_scanning_);
    QVERIFY(QDir().rmdir(missing));

    window_->activateWindow();
    QVERIFY(QTest::qWaitForWindowActive(window_));
    QTest::keyClick(window_->windowHandle(), Qt::Key_1, Qt::AltModifier);
    QTRY_COMPARE(window_->scene_->get_all_paths(), QStringList{photo});
    QTest::keyClick(window_->windowHandle(), Qt::Key_2, Qt::AltModifier);
    QTRY_VERIFY(window_->viewer_window_->isVisible());
    QCOMPARE(window_->viewer_window_->current_image_path(), single);
}

void window_test::recent_menu_shows_ampersand()
{
    const QString folder = directory_->filePath("a&b");
    const QString image = add_image("x&y.png");
    const QString missing = directory_->filePath("missing");
    QVERIFY(QDir().mkdir(folder));
    auto* recent = window_->findChild<QMenu*>("recent_menu");
    QVERIFY(recent);
    for (int mask = 0; mask < 4; ++mask)
    {
        window_->recent_folder_paths_ = {missing, image};
        window_->recent_image_paths_ = {missing, folder};
        QStringList expected;
        if (mask & 1) { window_->recent_folder_paths_.append(folder); expected.append(folder); }
        if (mask & 2) { window_->recent_image_paths_.append(image); expected.append(image); }
        recent->popup(QPoint(100, 100));
        recent->hide();
        QStringList labels, paths;
        for (auto* action : recent->actions())
        {
            QVERIFY(!action->menu());
            if (!action->isEnabled()) { continue; }
            labels.append(action->text());
            paths.append(action->data().toString());
        }
        QCOMPARE(paths, expected);
        QCOMPARE(labels.filter("&1 ").size(), mask != 0 ? 1 : 0);
        QCOMPARE(labels.filter("&2 ").size(), mask == 3 ? 1 : 0);
        QCOMPARE(labels.filter("a&&b").size(), mask & 1);
        QCOMPARE(labels.filter("x&&y").size(), (mask >> 1) & 1);
        if (!mask) { QVERIFY(!recent->actions().isEmpty() && !recent->actions().first()->isEnabled()); }
    }
}

void window_test::preview_keeps_selected_photo_position()
{
    const auto path = directory_->filePath("tall.png");
    QImage image(120, 3000, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    open_folder(directory_->path());
    auto* bar = window_->view_->verticalScrollBar();
    QTRY_VERIFY(bar->maximum() > 0);
    bar->setValue(0);
    QCOMPARE(window_->scene_->selected_path(), path);
    QSignalSpy changes(window_->scene_, &QGraphicsScene::selectionChanged);
    window_->on_image_double_clicked(path);
    QCOMPARE(bar->value(), 0);
    auto* viewer = window_->viewer_window_;
    QVERIFY(QTest::qWaitForWindowExposed(viewer));
    QTest::keyClick(viewer, Qt::Key_Escape);
    QTRY_VERIFY(!viewer->isVisible());
    // 窗口重新获得焦点时，场景坐标转换可能产生一个像素的舍入误差。
    QVERIFY(qAbs(bar->value()) <= 1);
    QCOMPARE(changes.count(), 0);
}

void window_test::trash_keeps_gallery_position()
{
    for (int i = 0; i < 200; ++i)
    {
        add_image(QString("%1.png").arg(i, 3, 10, QChar('0')));
    }
    open_folder(directory_->path());
    const QString removed = directory_->filePath("150.png");
    QVERIFY(window_->scene_->focus_path(removed));
    const auto* bar = window_->view_->verticalScrollBar();
    const int before = bar->value();
    QStringList remaining = window_->scene_->get_all_paths();
    remaining.removeOne(removed);
    QVERIFY(before > window_->view_->viewport()->height());

    trash(removed);

    // 立即检查，确认没有清空后重扫。
    QCOMPARE(window_->scene_->get_all_paths(), remaining);
    QVERIFY(status_text().contains("199 张图片"));
    // 布局可能异步完成；允许锚点图片移动不到一屏。
    QTRY_VERIFY2(qAbs(bar->value() - before) < window_->view_->viewport()->height(),
                 qPrintable(QString("%1 -> %2").arg(before).arg(bar->value())));
}

void window_test::trash_last_image_shows_empty_text()
{
    const QString image = add_image("only.png");
    open_folder(directory_->path());

    trash(image);

    QTRY_VERIFY(window_->scene_->get_all_paths().isEmpty());
    QTRY_VERIFY(!window_->is_scanning_);
    QVERIFY(status_text().contains("此文件夹没有可读取的图片"));
    QCOMPARE(empty_title(), QString("此文件夹没有可读取的图片"));
}

void window_test::empty_state_follows_gallery()
{
    QCOMPARE(empty_title(), QString("把图片或文件夹拖到这里"));

    add_image("full/a.png");
    QVERIFY(QDir(directory_->path()).mkdir("none"));
    window_->open_path(directory_->filePath("none"), false);
    QTRY_COMPARE(empty_title(), QString("此文件夹没有可读取的图片"));

    open_folder(directory_->filePath("full"));
    QCOMPARE(empty_title(), QString());

    window_->open_path(directory_->filePath("none"), false);
    QCOMPARE(empty_title(), QString("正在查找图片…"));
    QVERIFY(!window_->findChild<QPushButton*>("primary_action"));
    QTRY_COMPARE(empty_title(), QString("此文件夹没有可读取的图片"));
}

void window_test::empty_state_opens_folder_with_keyboard()
{
    QVERIFY(!window_->findChild<QPushButton*>("primary_action"));
    for (auto modifiers : {Qt::KeyboardModifiers(Qt::ControlModifier), Qt::ControlModifier | Qt::ShiftModifier})
    {
        window_->activateWindow();
        QVERIFY(QTest::qWaitForWindowActive(window_));
        bool opened = false;
        QTimer closer;
        connect(&closer, &QTimer::timeout, this, [&opened]()
        {
            if (auto* dialog = qobject_cast<QDialog*>(QApplication::activeModalWidget()))
            {
                opened = qobject_cast<open_dialog*>(dialog) != nullptr;
                dialog->reject();
            }
        });
        closer.start(10);
        QTest::keyClick(window_->windowHandle(), Qt::Key_O, modifiers);
        QTRY_VERIFY(opened);
    }
}

void window_test::image_picker_includes_installed_formats()
{
    open_dialog dialog(directory_->path());
    const auto* model = dialog.findChild<QFileSystemModel*>();
    QVERIFY(model);
    const auto filters = model->nameFilters();
    for (const auto& format : QImageReader::supportedImageFormats())
    {
        const auto glob = "*." + QString::fromLatin1(format);
        QVERIFY2(filters.contains(glob), qPrintable(glob));
    }
    QVERIFY(filters.contains("*.pam"));
    if (filters.contains("*.ppm")) { QVERIFY(filters.contains("*.pnm")); }
}

void window_test::picker_browses_without_committing()
{
    const QString file = add_image("旅行相册/山景.png");
    window_->last_open_dir_ = directory_->path();
    const auto folders = window_->recent_folder_paths_;
    const auto images = window_->recent_image_paths_;
    auto* open = window_->findChild<QAction*>("gallery_open");
    QVERIFY(open);
    QTimer::singleShot(0, window_, [&]()
    {
        auto* dialog = qobject_cast<open_dialog*>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        const auto cleanup = qScopeGuard([dialog]() { dialog->reject(); });
        auto* list = dialog->findChild<QListView*>();
        QVERIFY(list);
        QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 1);
        QTest::keyClick(list, Qt::Key_Home);
        QTest::keyClick(list, Qt::Key_Right);
        QCOMPARE(dialog->selected_path(), QFileInfo(file).absolutePath());
        QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 1);
        QTest::keyClick(list, Qt::Key_Home);
        QCOMPARE(dialog->selected_path(), file);
        QTest::keyClick(list, Qt::Key_Backspace);
        QCOMPARE(dialog->selected_path(), directory_->path());
    });
    open->trigger();
    QCOMPARE(window_->last_open_dir_, directory_->path());
    QCOMPARE(window_->recent_folder_paths_, folders);
    QCOMPARE(window_->recent_image_paths_, images);
    QVERIFY(!window_->viewer_window_);
}

void window_test::picker_accepts_current_or_selected_folder()
{
    const QString album = directory_->filePath("album");
    QVERIFY(QDir().mkdir(album));
    for (bool select : {false, true})
    {
        open_dialog dialog(directory_->path());
        dialog.show();
        auto* list = dialog.findChild<QListView*>();
        QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 1);
        QVERIFY(!list->selectionModel()->hasSelection());
        if (select) { QTest::keyClick(list, Qt::Key_Home); }
        auto* button = dialog.findChild<QDialogButtonBox*>()->button(QDialogButtonBox::Open);
        QCOMPARE(button->text(), select ? QString("打开") : QString("打开当前文件夹"));
        QTest::mouseClick(button, Qt::LeftButton);
        QCOMPARE(dialog.result(), int(QDialog::Accepted));
        QCOMPARE(dialog.selected_path(), select ? album : directory_->path());
    }
}

void window_test::picker_filters_hidden_and_non_images()
{
    const QString file = add_image("picture.PNG");
#ifdef Q_OS_WIN
    const auto hidden = QDir::toNativeSeparators(add_image(".hidden.png")).toStdWString();
    QVERIFY(SetFileAttributesW(hidden.c_str(), FILE_ATTRIBUTE_HIDDEN));
#else
    add_image(".hidden.png");
#endif
    QFile text(directory_->filePath("ignored.txt"));
    QVERIFY(text.open(QIODevice::WriteOnly));
    text.close();
    open_dialog dialog(directory_->path());
    dialog.show();
    auto* list = dialog.findChild<QListView*>();
    QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 1);
    QTest::keyClick(list, Qt::Key_Home);
    QCOMPARE(dialog.selected_path(), file);
    dialog.findChild<QCheckBox*>()->click();
    QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 2);
    QVERIFY(!list->selectionModel()->hasSelection());
    dialog.findChild<QCheckBox*>()->click();
    QTRY_COMPARE(list->model()->rowCount(list->rootIndex()), 1);
    QTest::keyClick(list, Qt::Key_Home);
    QTest::keyClick(list, Qt::Key_Return);
    QCOMPARE(dialog.result(), int(QDialog::Accepted));
    QCOMPARE(dialog.selected_path(), file);
}

void window_test::picker_accepts_typed_paths()
{
    add_image("album/test.png");
    for (const QString& name : {QString("album"), QString("album/test.png")})
    {
        open_dialog dialog(directory_->path());
        dialog.show();
        auto* input = dialog.findChild<QLineEdit*>();
        QVERIFY(input);
        input->setFocus();
        input->selectAll();
        QTest::keyClicks(input, "missing.png");
        QTest::keyClick(input, Qt::Key_Return);
        QVERIFY(dialog.isVisible());
        input->selectAll();
        QTest::keyClicks(input, name);
        QTest::keyClick(input, Qt::Key_Return);
        QCOMPARE(dialog.result(), int(QDialog::Accepted));
        QCOMPARE(dialog.selected_path(), directory_->filePath(name));
    }
}

void window_test::empty_state_keeps_context_menu_and_drop()
{
    auto* title = window_->findChild<QLabel*>("empty_title");
    QVERIFY(title != nullptr && title->isVisible());
    bool menu_seen = false;
    QTimer closer;
    connect(&closer, &QTimer::timeout, this, [&menu_seen]()
    {
        if (auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget()))
        {
            menu_seen = true;
            menu->close();
        }
    });
    closer.start(10);
    const QPoint center = title->rect().center();
    QContextMenuEvent menu_event(QContextMenuEvent::Mouse, center, title->mapToGlobal(center));
    QApplication::sendEvent(title, &menu_event);
    QTRY_VERIFY(menu_seen);

    for (QWidget* widget = title; widget != window_; widget = widget->parentWidget())
    {
        QVERIFY2(!widget->acceptDrops(), qPrintable(widget->objectName()));
    }
}

void window_test::scrollbar_handle_only_when_scrollable()
{
    const auto* bar = window_->view_->verticalScrollBar();
    QVERIFY(!bar->isEnabled());
    for (int i = 0; i < 80; ++i)
    {
        add_image(QString("%1.png").arg(i));
    }
    open_folder(directory_->path());
    QTRY_VERIFY(bar->maximum() > 0);
    QVERIFY(bar->isEnabled());
}

void window_test::trash_confirmation_shows_literal_name()
{
#ifdef Q_OS_WIN
    // Windows 文件名不能含尖括号，检查 HTML 实体也按原文保留。
    const QString name = "&lt;img src=q&gt;.png";
#else
    const QString name = "<img src=q>.png";
#endif
    const QString path = add_image(name);
    open_folder(directory_->path());
    auto format = Qt::AutoText;
    QString text;
    QTimer::singleShot(0, window_, [&]()
    {
        if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget()))
        {
            format = box->textFormat();
            text = box->text();
            box->reject();
        }
    });
    emit window_->scene_->request_move_to_trash(path);
    QVERIFY(text.contains(name));
    QCOMPARE(format, Qt::PlainText);
    QVERIFY(QFileInfo::exists(path));
}

void window_test::trash_rejects_directory_replacing_image()
{
    const QString path = add_image("1.png");
    bool replaced = false;
    QTimer answer;
    connect(&answer, &QTimer::timeout, this, [&]()
    {
        auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget());
        if (box == nullptr) { return; }
        if (auto* yes = box->button(QMessageBox::Yes))
        {
            replaced = QFile::remove(path) && QDir().mkdir(path);
            yes->click();
        }
        else
        {
            box->accept();
        }
    });
    answer.start(10);
    emit window_->scene_->request_move_to_trash(path);
    QVERIFY(replaced);
    QVERIFY(QFileInfo(path).isDir());
}

void window_test::reopened_preview_keeps_full_screen()
{
    const QString first = add_image("1.png");
    const QString second = add_image("2.png");
    window_->open_path(first, false);
    auto* viewer = window_->viewer_window_;
    QVERIFY(viewer != nullptr);
    viewer->showFullScreen();
    QTRY_VERIFY(viewer->isFullScreen());
    viewer->showMinimized();
    QTRY_VERIFY(viewer->isMinimized());

    window_->open_path(second, false);

    QTRY_VERIFY(!viewer->isMinimized());
    QVERIFY(viewer->isFullScreen());
}

void window_test::delete_key_trashes_and_selects_next()
{
    QStringList paths;
    for (int i = 0; i < 4; ++i)
    {
        paths.append(add_image(QString("%1.png").arg(i)));
    }
    open_folder(directory_->path());
    QVERIFY(window_->scene_->focus_path(paths[1]));
    window_->activateWindow();
    QVERIFY(QTest::qWaitForWindowActive(window_));
    window_->view_->setFocus();
    QTimer confirm;
    connect(&confirm, &QTimer::timeout, this, []()
    {
        if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget()))
        {
            box->button(QMessageBox::Yes)->click();
        }
    });
    confirm.start(10);
    QTest::keyClick(window_->view_, Qt::Key_Delete);
    QCOMPARE(window_->scene_->selected_path(), paths[2]);
    // 没有窗口管理器时，对话框关闭后不会自动激活主窗口。
    window_->activateWindow();
    QTRY_COMPARE(QApplication::activeWindow(), window_);
    QTest::keyClick(window_->view_, Qt::Key_Delete);
    QCOMPARE(window_->scene_->selected_path(), paths[3]);
    // 没有窗口管理器时，对话框关闭后不会自动激活主窗口。
    window_->activateWindow();
    QTRY_COMPARE(QApplication::activeWindow(), window_);
    // 删除末张后选中新的末张。
    QTest::keyClick(window_->view_, Qt::Key_Delete);
    QTRY_COMPARE(window_->scene_->selected_path(), paths[0]);
    QCOMPARE(window_->scene_->get_all_paths(), QStringList{paths[0]});
}

void window_test::trash_confirmation_belongs_to_preview()
{
    const QString path = add_image("a.png");
    window_->open_path(path, false);
    auto* viewer = window_->viewer_window_;
    viewer->activateWindow();
    QTRY_COMPARE(QApplication::activeWindow(), viewer);
    const QWidget* owner = nullptr;
    QTimer::singleShot(0, window_, [&owner]()
    {
        if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget()))
        {
            owner = box->parentWidget();
            box->reject();
        }
    });
    QTest::keyClick(viewer->findChild<QGraphicsView*>(), Qt::Key_Delete);
    QCOMPARE(owner, viewer);
}

void window_test::trash_foreign_image_keeps_gallery()
{
    add_image("gallery/a.png");
    const QString last = add_image("gallery/b.png");
    const QString foreign = add_image("other/c.png");
    open_folder(directory_->filePath("gallery"));
    const QStringList paths = window_->scene_->get_all_paths();
    const QString status = status_text();
    QVERIFY(window_->scene_->focus_path(last));
    window_->open_path(foreign, false);

    trash(foreign);

    QCOMPARE(window_->scene_->get_all_paths(), paths);
    QCOMPARE(window_->scene_->selectedItems().size(), 1);
    QCOMPARE(status_text(), status);
}

void window_test::trash_listed_image_while_scanning()
{
    const QString first = add_image("1.png");
    const QString second = add_image("2.png");
    const QString third = add_image("3.png");
    const int session = begin_manual_scan();
    window_->on_scan_batch_received({{first, QSize(40, 30)}, {second, QSize(40, 30)}}, session);

    trash(first);
    QVERIFY(status_text().contains("正在读取图片信息… 1 张"));
    window_->on_scan_batch_received({{third, QSize(40, 30)}}, session);
    window_->on_scan_all_finished(3, 10, session);

    QCOMPARE(window_->scene_->get_all_paths(), (QStringList{second, third}));
    QVERIFY(status_text().contains("2 张图片"));
}

void window_test::trash_queued_image_while_scanning()
{
    const QString first = add_image("1.png");
    const QString second = add_image("2.png");
    const QString third = add_image("3.png");
    const int session = begin_manual_scan();
    window_->on_scan_batch_received({{first, QSize(40, 30)}}, session);
    window_->on_image_double_clicked(first);

    trash(second);
    window_->on_scan_batch_received({{second, QSize(40, 30)}, {third, QSize(40, 30)}}, session);
    window_->on_scan_all_finished(3, 10, session);

    QCOMPARE(window_->scene_->get_all_paths(), (QStringList{first, third}));
    QVERIFY(status_text().contains("2 张图片"));
    QCOMPARE(preview_position(), QString("1 / 2"));
}

void window_test::preview_uses_gallery_thumbnail_while_decoding()
{
    const QString first = directory_->filePath("1.png");
    const QString second = directory_->filePath("2.png");
    QImage image(1600, 800, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(first));
    image.fill(Qt::green);
    QVERIFY(image.save(second));
    open_folder(directory_->path());
    const auto ready = [this]()
    {
        int count = 0;
        for (auto* item : window_->scene_->items())
        {
            const auto* card = dynamic_cast<waterfall_item*>(item);
            if (card && card->state() == waterfall_item::load_state::ready) { ++count; }
        }
        return count;
    };
    QTRY_COMPARE(ready(), 2);

    pool_blocker pending;
    window_->on_image_double_clicked(first);
    auto* viewer = window_->viewer_window_;
    auto* view = viewer->findChild<QGraphicsView*>();
    viewer->resize(800, 600);
    QVERIFY(QTest::qWaitForWindowExposed(viewer));
    auto* viewport = view->viewport();
    const auto center_color = [viewport]()
    {
        return viewport->grab(QRect(viewport->rect().center(), QSize(1, 1))).toImage().pixelColor(0, 0);
    };
    QCOMPARE(center_color(), QColor(Qt::red));
    QCOMPARE(viewport->grab(QRect(30, viewport->height() / 2, 1, 1)).toImage().pixelColor(0, 0), QColor(Qt::red));
    QVERIFY(viewer->findChild<QLabel*>("status_zoom")->text().isEmpty());
    QTest::keyClick(viewer, Qt::Key_Right);
    QCOMPARE(viewer->current_image_path(), second);
    QCOMPARE(center_color(), QColor(Qt::green));
    QTRY_COMPARE(viewer->findChild<QLabel*>("status_image_info")->text(), QString("正在打开 2.png…"));
    QCOMPARE(center_color(), QColor(Qt::green));

    pending.unblock();
    QTRY_VERIFY(viewer->windowTitle().contains("2.png (1600x800)"));
    const auto items = view->scene()->items();
    QCOMPARE(items.size(), 1);
    const auto* original = qgraphicsitem_cast<QGraphicsPixmapItem*>(items.first());
    QVERIFY(original);
    QCOMPARE(original->pixmap().size(), image.size());
    QCOMPARE(center_color(), QColor(Qt::green));
}

void window_test::preview_rejects_replaced_thumbnail_data()
{
    QTest::addColumn<bool>("keep_size");
    QTest::newRow("mtime") << true;
    QTest::newRow("bytes") << false;
}

void window_test::preview_rejects_replaced_thumbnail()
{
    QFETCH(bool, keep_size);
    const QString path = add_image("replace.bmp");
    const auto modified = QDateTime::fromSecsSinceEpoch(1700000000);
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(modified, QFileDevice::FileModificationTime));
    file.close();
    open_folder(directory_->path());
    QCOMPARE(window_->scene_->selectedItems().size(), 1);
    const auto* card = dynamic_cast<waterfall_item*>(window_->scene_->selectedItems().constFirst());
    QVERIFY(card);
    QTRY_COMPARE(card->state(), waterfall_item::load_state::ready);
    QImage replacement(keep_size ? 40 : 50, 30, QImage::Format_RGB32);
    replacement.fill(Qt::red);
    QVERIFY(replacement.save(path));
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(keep_size ? modified.addSecs(2) : modified, QFileDevice::FileModificationTime));
    file.close();

    pool_blocker pending;
    window_->on_image_double_clicked(path);
    auto* viewer = window_->viewer_window_;
    auto* view = viewer->findChild<QGraphicsView*>();
    QTRY_COMPARE(viewer->findChild<QLabel*>("status_image_info")->text(), QString("正在打开 replace.bmp…"));
    QVERIFY(view->scene()->items().isEmpty());
    pending.unblock();
    QTRY_VERIFY(viewer->windowTitle().startsWith("Viewer - replace.bmp"));
    const auto* original = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    QVERIFY(original);
    QCOMPARE(original->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
}

void window_test::preview_follows_running_scan()
{
    const QString first = add_image("1.png");
    const QString second = add_image("2.png");
    const QString third = add_image("3.png");
    const int session = begin_manual_scan();
    window_->on_scan_batch_received({{first, QSize(40, 30)}}, session);
    window_->open_path(first, false);
    QCOMPARE(preview_position(), QString("1 / 1"));

    window_->on_scan_batch_received({{second, QSize(40, 30)}, {third, QSize(40, 30)}}, session);

    QCOMPARE(preview_position(), QString("1 / 3"));
}

void window_test::preview_ignores_scan_data()
{
    QTest::addColumn<QString>("source");
    QTest::newRow("external") << "external";
    QTest::newRow("folder") << "folder";
    QTest::newRow("sort") << "sort";
}

void window_test::preview_ignores_scan()
{
    QFETCH(QString, source);
    const QString first = add_image("gallery/1.png");
    add_image("gallery/2.png");
    const QString other = add_image("other/3.png");
    if (source == "external")
    {
        window_->open_path(directory_->filePath("gallery"), false);
        window_->open_path(other, false);
    }
    else
    {
        const int session = begin_manual_scan();
        window_->on_scan_batch_received({{first, QSize(40, 30)}}, session);
        window_->on_image_double_clicked(first);
        if (source == "folder")
        {
            window_->open_path(directory_->filePath("other"), false);
        }
        else
        {
            emit window_->scene_->request_sort(1, !window_->sort_descending_);
        }
    }

    QTRY_VERIFY(!window_->is_scanning_);
    QVERIFY(!window_->scene_->get_all_paths().isEmpty());
    QCOMPARE(preview_position(), QString("1 / 1"));
}

void window_test::selection_info_keeps_percent_sequences()
{
    const QString name = "a%2Cb%3Dc%4.png";
    const QString path = add_image(name);
    open_folder(directory_->path());
    QTRY_COMPARE(window_->findChild<QLabel*>("status_info")->text(),
                 name + " | 40x30 | " + file_size_text(QFileInfo(path).size()));
}

void window_test::file_manager_uri_escapes_separators()
{
    const QString path = QDir(directory_->path()).absoluteFilePath("含 空格,逗号%2C#.png");
    const QString uri = file_manager_uri(path);
    QVERIFY2(uri.endsWith("/%E5%90%AB%20%E7%A9%BA%E6%A0%BC%2C%E9%80%97%E5%8F%B7%252C%23.png"), qPrintable(uri));
    QCOMPARE(QUrl(uri).toLocalFile(), path);
    const QStringList parts{"a", "含 空格", "#", ",", "%2C", "&", "+", "%3"};
    for (const QString& a : parts)
    {
        for (const QString& b : parts)
        {
            const auto file = directory_->filePath(a + b + ".png");
            const auto encoded = file_manager_uri(file);
            QVERIFY(!encoded.contains(','));
            QCOMPARE(QUrl(encoded).toLocalFile(), file);
        }
    }
}

void window_test::reveal_path_with_comma()
{
#ifndef Q_OS_LINUX
    QSKIP("dbus-send 只在 Linux 使用");
#else
    // 用假的 dbus-send 记录参数，检查文件管理器实际收到的内容。
    const QString path = add_image("含 空格,逗号%2C#.png");
    const QString log = directory_->filePath("args.txt");
    QFile script(directory_->filePath("bin/dbus-send"));
    QVERIFY(QDir().mkpath(directory_->filePath("bin")));
    QVERIFY(script.open(QIODevice::WriteOnly));
    script.write("#!/bin/sh\nprintf '%s\\n' \"$@\" > \"" + log.toUtf8() + ".part\"\nmv \"" + log.toUtf8() +
                 ".part\" \"" + log.toUtf8() + "\"\n");
    script.close();
    QVERIFY(script.setPermissions(QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));
    const QByteArray previous = qgetenv("PATH");
    qputenv("PATH", QFile::encodeName(directory_->filePath("bin")) + ":" + previous);
    const auto restore = qScopeGuard([previous]() { qputenv("PATH", previous); });

    emit window_->scene_->request_reveal_path(path);

    QTRY_VERIFY(QFileInfo::exists(log));
    QFile output(log);
    QVERIFY(output.open(QIODevice::ReadOnly));
    const QStringList uris = QString::fromUtf8(output.readAll()).split('\n').filter("array:string:");
    QCOMPARE(uris.size(), 1);
    const QString uri = uris.first().mid(QString("array:string:").size());
    QVERIFY2(!uri.contains(','), qPrintable(uri));
    QCOMPARE(QUrl(uri).toLocalFile(), path);
#endif
}

void window_test::reveal_falls_back_to_parent_on_error()
{
#ifndef Q_OS_LINUX
    QSKIP("dbus-send 只在 Linux 使用");
#else
    const QString path = add_image("相册/1.png");
    const QByteArray previous = qgetenv("PATH");
    const auto restore = qScopeGuard([previous]()
    {
        qputenv("PATH", previous);
        QDesktopServices::unsetUrlHandler("file");
    });
    QSignalSpy opened(this, &window_test::opened_folder);
    QDesktopServices::setUrlHandler("file", this, "opened_folder");
    qputenv("PATH", QFile::encodeName(directory_->path()));
    emit window_->scene_->request_reveal_path(path);
    QTRY_COMPARE(opened.size(), 1);
    QCOMPARE(opened.first().first().toUrl().toLocalFile(), QFileInfo(path).absolutePath());

    QFile script(directory_->filePath("dbus-send"));
    QVERIFY(script.open(QIODevice::WriteOnly));
    script.write("#!/bin/sh\nexit 1\n");
    script.close();
    QVERIFY(script.setPermissions(QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));
    emit window_->scene_->request_reveal_path(path);
    QTRY_COMPARE(opened.size(), 2);
    QCOMPARE(opened.last().first().toUrl().toLocalFile(), QFileInfo(path).absolutePath());
#endif
}

void window_test::shortcut_table_lists_preview_shortcuts()
{
    window_->show();
    QVERIFY(QTest::qWaitForWindowActive(window_));
    QStringList actual;
    QTimer::singleShot(0, window_, [&actual]()
    {
        auto* dialog = qobject_cast<QDialog*>(QApplication::activeModalWidget());
        QVERIFY(dialog != nullptr);
        const auto* table = dialog->findChild<QTableWidget*>();
        for (int row = 0; row < table->rowCount(); ++row)
        {
            if (table->columnSpan(row, 0) == 2) { actual.append(table->item(row, 0)->text()); }
            else
            {
                actual.append(table->item(row, 0)->text() + '=' +
                              table->item(row, 1)->data(Qt::AccessibleTextRole).toString());
            }
        }
        dialog->reject();
    });
    QTest::keyClick(window_, Qt::Key_Question);

    QCOMPARE(actual.first(), QString("图库"));
    QVERIFY(actual.contains("打开图片或文件夹=Ctrl+O"));
    QVERIFY(actual.contains("预览"));
    QVERIFY(actual.contains("上一张=← / H / Backspace"));
    QVERIFY(actual.contains("下一张=→ / L / Space"));
}

int main(int argc, char** argv) { return run_isolated_test<window_test>(argc, argv); }

#include "window_test.moc"
