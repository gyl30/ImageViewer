#include "test_main.h"

#include <QAction>
#include <QActionGroup>
#include <QBuffer>
#include <QClipboard>
#include <QContextMenuEvent>
#include <QDialog>
#include <QElapsedTimer>
#include <QFile>
#include <QGraphicsPixmapItem>
#include <QGraphicsTextItem>
#include <QGraphicsView>
#include <QImageWriter>
#include <QLabel>
#include <QMenu>
#include <QMovie>
#include <QPainter>
#include <QPointer>
#include <QRandomGenerator>
#include <QScopeGuard>
#include <QScrollBar>
#include <QSemaphore>
#include "pool_blocker.h"
#include <QSettings>
#include <QSignalSpy>
#include <QStatusBar>
#include <QTableWidget>
#include <QThread>
#include <QTimer>
#include <QToolBar>
#include <algorithm>
#include <atomic>
#include <limits>
#include <memory>
#include "file_size_text.h"
#include "image_viewer_window.h"
#include "image_decode.h"
#include "image_pipeline.h"
#include "jpeg_region_reader.h"
#include "jpeg_tiles_item.h"
#include <zlib.h>

namespace
{
constexpr char kAnimatedGif[] =
    "R0lGODlhAgACAIEAAP8AAAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAAAgACAAAIBgABCAQQEAAh+QQBCgABACwAAAAAAgACAIEAAP8AAAAAAAAAAAAIBgABCAQQEAA7";
constexpr int kGifHeaderBytes = 25;
constexpr int kGifFirstFrameBytes = 80;
constexpr char kIntervalKey[] = "viewer_window/slideshow_interval_ms";
constexpr char kLoopKey[] = "viewer_window/slideshow_loop_enabled";

QByteArray animated_gif() { return QByteArray::fromBase64(kAnimatedGif); }

void set_slideshow(int interval_ms, bool loop)
{
    QSettings settings("gyl30", "ImageViewer");
    settings.setValue(kIntervalKey, interval_ms);
    settings.setValue(kLoopKey, loop);
}

QAction* find_action(const image_viewer_window& viewer, const QString& text)
{
    const auto actions = viewer.findChildren<QAction*>();
    const auto it = std::find_if(actions.cbegin(), actions.cend(), [&text](const QAction* action) { return action->text() == text; });
    return it == actions.cend() ? nullptr : *it;
}

QString displayed_name(const QString& path) { return "Viewer - " + QFileInfo(path).fileName() + " ("; }

bool is_displaying(const image_viewer_window& viewer, const QString& path)
{
    const auto items = viewer.findChild<QGraphicsView*>()->scene()->items();
    return viewer.windowTitle().startsWith(displayed_name(path)) && items.size() == 1 &&
           qgraphicsitem_cast<QGraphicsPixmapItem*>(items.first()) != nullptr;
}

jpeg_tiles_item* tiles_item(const image_viewer_window& viewer)
{
    for (auto* item : viewer.findChild<QGraphicsView*>()->scene()->items())
    {
        if (auto* tiles = dynamic_cast<jpeg_tiles_item*>(item)) { return tiles; }
    }
    return nullptr;
}

QSize base_size(const image_viewer_window& viewer)
{
    const auto items = viewer.findChild<QGraphicsView*>()->scene()->items();
    const auto* item = items.isEmpty() ? nullptr : qgraphicsitem_cast<QGraphicsPixmapItem*>(items.last());
    return item ? item->pixmap().size() : QSize();
}

bool tiles_supported(const QString& path)
{
    QFile file(path);
    return file.open(QIODevice::ReadOnly) && jpeg_region_reader::supports(file, QImageReader(path).size());
}

bool is_showing_failure(const image_viewer_window& viewer)
{
    const auto items = viewer.findChild<QGraphicsView*>()->scene()->items();
    const auto* text = items.size() == 1 ? qgraphicsitem_cast<QGraphicsTextItem*>(items.first()) : nullptr;
    return viewer.windowTitle() == "加载图片失败" && text != nullptr && text->toPlainText().startsWith("加载图片失败：") &&
           viewer.findChild<QLabel*>("status_image_info")->text().isEmpty();
}

void wait_for_decodes()
{
    QCoreApplication::processEvents();
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::processEvents();
}

// 不等真实时长，直接触发空闲释放。
void release_idle_memory(const image_viewer_window& viewer)
{
    auto* timer = viewer.findChild<QTimer*>("cache_idle_timer");
    QVERIFY(timer->isActive());
    timer->start(0);
    QTRY_VERIFY(!timer->isActive());
}

}    // namespace

class viewer_test : public QObject
{
    Q_OBJECT

   private slots:
    void initTestCase();
    void cleanupTestCase();
    void init();
    void slideshow_waits_for_decode();
    void slideshow_restarts_on_manual_navigation();
    void slideshow_pause_and_resume();
    void slideshow_waits_for_modal_dialog();
    void slideshow_waits_for_preview_menu();
    void slideshow_stops_on_close();
    void slideshow_loop_setting_survives_repeated_closes_data();
    void slideshow_loop_setting_survives_repeated_closes();
    void slideshow_end_of_list_data();
    void slideshow_end_of_list();
    void slideshow_single_image_loop();
    void slideshow_passes_failures_and_movies();
    void slideshow_ignores_invalid_interval_data();
    void slideshow_ignores_invalid_interval();
    void zoom_stays_in_range();
    void double_click_toggles_actual_size();
    void jpeg_preview_preserves_size_and_detail();
    void jpeg_prefetch_tracks_navigation_and_zoom();
    void jpeg_resize_rechecks_file_version();
    void jpeg_zoom_decodes_only_needed_detail();
    void jpeg_fit_width_decodes_to_viewport();
    void jpeg_detail_survives_rapid_changes();
    void large_detail_reclaims_and_resumes_prefetch();
    void jpeg_region_reader_matches_full_decode();
    void jpeg_tiles_match_full_decode_data();
    void jpeg_tiles_match_full_decode();
    void jpeg_tiles_recheck_file_version();
    void jpeg_region_reader_rejects_bad_requests();
    void jpeg_tiles_stay_within_budget();
    void jpeg_tiles_ignore_replaced_layer();
    void jpeg_tiles_pause_while_minimized();
    void jpeg_tiles_survive_viewer_destruction();
    void preview_cache_makes_room_by_age();
    void jpeg_revisit_reuses_reduced_frame();
    void wheel_turns_page_when_image_fits();
    void wheel_motion_is_local_to_the_image();
    void generated_file_sizes();
    void context_menu_acts_on_current_image();
    void boundary_navigation_is_reported();
    void full_screen_hides_bars();
    void orientation_follows_screen_data();
    void orientation_follows_screen();
    void title_keeps_percent_in_name();
    void title_tracks_list_changes();
    void generated_list_changes();
    void slow_decode_shows_loading_hint();
    void loading_thumbnail_lifetime();
    void navigation_holds_only_the_last_displayed_frame();
    void navigation_replaces_the_previous_frame_with_a_thumbnail();
    void preview_cache_evicts_by_bytes();
    void preview_history_shrinks_while_idle();
    void large_png_reserves_space_before_decode();
    void preview_cache_preserves_high_depth_transparency();
    void clearing_preview_cache_preserves_shared_pixels();
    void cancelled_decode_does_not_return_partial_pixels();
    void rapid_navigation_reopens_cancelled_images();
    void repeat_preview_while_decode_pending();
    void prefetch_follows_navigation();
    void prefetch_respects_pixel_depth();
    void prefetch_rechecks_file();
    void close_discards_pending_prefetch();
    void idle_release_keeps_neighbours();
    void minimized_release_restores_prefetch();
    void minimized_backtrack_data();
    void minimized_backtrack();
    void minimized_window_pauses_movie();
    void minimized_window_keeps_finished_movie_stopped();
    void minimized_window_pauses_slideshow();
    void failure_text_follows_theme();
    void broken_gif_reports_failure();
    void partial_gif_is_displayed();
    void full_screen_restores_state_data();
    void full_screen_restores_state();
    void full_screen_action_follows_window();
    void status_shows_png_text();
    void preview_limits();
    void pam_samples();
    void status_shows_jpeg_exif();
    void shortcut_table_is_complete();

   private:
    QString write_image(const QString& name, const QSize& size = QSize(40, 20)) const;
    QString write_file(const QString& name, const QByteArray& data) const;
    QString write_pattern_jpeg(const QString& name, const QSize& size, bool progressive, int exif_orientation = 1) const;

    QStringList fill_history(preview_controller& previews, int count) const;
    QTemporaryDir dir_;
    QVariant saved_interval_;
    QVariant saved_loop_;
};

QString viewer_test::write_image(const QString& name, const QSize& size) const
{
    const QString path = dir_.filePath(name);
    QImage image(size, QImage::Format_RGB32);
    image.fill(Qt::blue);
    return image.save(path) ? path : QString();
}

QString viewer_test::write_file(const QString& name, const QByteArray& data) const
{
    QFile file(dir_.filePath(name));
    return file.open(QIODevice::WriteOnly) && file.write(data) == data.size() ? file.fileName() : QString();
}

QString viewer_test::write_pattern_jpeg(const QString& name, const QSize& size, bool progressive, int exif_orientation) const
{
    QImage image(size, QImage::Format_RGB32);
    for (int y = 0; y < size.height(); ++y)
    {
        auto* line = reinterpret_cast<QRgb*>(image.scanLine(y));
        for (int x = 0; x < size.width(); ++x) { line[x] = qRgb(x * 255 / size.width(), (x / 37 + y / 53) % 5 * 50, y * 255 / size.height()); }
    }
    QByteArray data;
    QBuffer buffer(&data);
    QImageWriter writer(&buffer, "jpeg");
    writer.setProgressiveScanWrite(progressive);
    if (!writer.write(image)) { return {}; }
    auto exif = QByteArray::fromHex("ffe1002245786966000049492a0008000000010012010300010000000100000000000000");
    exif[28] = static_cast<char>(exif_orientation);
    return write_file(name, data.insert(2, exif));
}

void viewer_test::initTestCase()
{
    QVERIFY(dir_.isValid());
    const QSettings settings("gyl30", "ImageViewer");
    saved_interval_ = settings.value(kIntervalKey, 3000);
    saved_loop_ = settings.value(kLoopKey, false);
}

void viewer_test::cleanupTestCase() { set_slideshow(saved_interval_.toInt(), saved_loop_.toBool()); }

void viewer_test::init() { set_slideshow(100, false); }

void viewer_test::slideshow_waits_for_decode()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    {
        const pool_blocker blocker;
        viewer.set_image_path(paths[0]);
        find_action(viewer, "幻灯片")->trigger();
        QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 500));
    }
    QStringList left_titles;
    connect(&viewer, &image_viewer_window::current_image_changed, &viewer, [&]() { left_titles.append(viewer.windowTitle()); });
    QTRY_VERIFY(is_displaying(viewer, paths[2]));
    QCOMPARE(left_titles.size(), 2);
    QVERIFY(left_titles[0].startsWith(displayed_name(paths[0])));
    QVERIFY(left_titles[1].startsWith(displayed_name(paths[1])));
}

void viewer_test::slideshow_restarts_on_manual_navigation()
{
    set_slideshow(1000, false);
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    find_action(viewer, "幻灯片")->trigger();
    QTest::qWait(600);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    QElapsedTimer elapsed;
    elapsed.start();
    find_action(viewer, "下一张")->trigger();
    QTRY_COMPARE(viewer.current_image_path(), paths[2]);
    QVERIFY2(elapsed.elapsed() >= 900, qPrintable(QString::number(elapsed.elapsed())));
}

void viewer_test::slideshow_pause_and_resume()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    auto* play = find_action(viewer, "幻灯片");
    {
        const pool_blocker blocker;
        viewer.set_image_path(paths[0]);
        play->trigger();
        play->trigger();
    }
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 300));
    play->trigger();
    play->trigger();
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 300));
    play->trigger();
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::slideshow_waits_for_modal_dialog()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    find_action(viewer, "幻灯片")->trigger();

    QDialog dialog(&viewer);
    dialog.setModal(true);
    dialog.show();
    QTRY_COMPARE(QApplication::activeModalWidget(), &dialog);
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 300));
    dialog.reject();
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::slideshow_waits_for_preview_menu()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    find_action(viewer, "幻灯片")->trigger();
    auto* viewport = viewer.findChild<QGraphicsView*>()->viewport();
    QTimer::singleShot(300, &viewer, []()
    {
        if (auto* menu = QApplication::activePopupWidget()) { menu->close(); }
    });
    QContextMenuEvent event(QContextMenuEvent::Mouse, QPoint(50, 50), viewport->mapToGlobal(QPoint(50, 50)));
    QApplication::sendEvent(viewport, &event);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::slideshow_stops_on_close()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    auto* play = find_action(viewer, "幻灯片");
    play->trigger();
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    viewer.close();
    QVERIFY(!play->isChecked());
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 300));
}

void viewer_test::slideshow_loop_setting_survives_repeated_closes_data()
{
    QTest::addColumn<bool>("background");
    QTest::newRow("local") << false;
    QTest::newRow("worker") << true;
}

void viewer_test::slideshow_loop_setting_survives_repeated_closes()
{
    QFETCH(bool, background);
    QSemaphore resume;
    QThread worker;
    if (background)
    {
        connect(&worker, &QThread::started, &worker, [&resume]() { resume.acquire(); }, Qt::DirectConnection);
        worker.start();
    }
    {
        const auto stop = qScopeGuard([&]()
        {
            resume.release();
            worker.quit();
            worker.wait();
        });
        image_viewer_window viewer(nullptr, {}, background ? &worker : nullptr);
        auto* loop = find_action(viewer, "循环播放");
        QVERIFY(loop);
        for (const bool enabled : {true, false, true})
        {
            viewer.show();
            loop->trigger();
            QVERIFY(viewer.close());

            image_viewer_window restored;
            const auto* restored_loop = find_action(restored, "循环播放");
            QVERIFY(restored_loop);
            QCOMPARE(restored_loop->isChecked(), enabled);
        }
    }
    QVERIFY(QSettings("gyl30", "ImageViewer").value(kLoopKey).toBool());
}

void viewer_test::slideshow_end_of_list_data()
{
    QTest::addColumn<bool>("loop");
    QTest::newRow("stop") << false;
    QTest::newRow("loop") << true;
}

void viewer_test::slideshow_end_of_list()
{
    QFETCH(bool, loop);
    set_slideshow(100, loop);
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[1]);
    auto* play = find_action(viewer, "幻灯片");
    play->trigger();
    if (loop)
    {
        QTRY_VERIFY(is_displaying(viewer, paths[0]));
        QVERIFY(play->isChecked());
        return;
    }
    QTRY_VERIFY(!play->isChecked());
    QVERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::slideshow_single_image_loop()
{
    set_slideshow(100, true);
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.set_image_list({paths[0]});
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    const QSignalSpy changes(&viewer, &image_viewer_window::current_image_changed);
    auto* play = find_action(viewer, "幻灯片");
    play->trigger();
    QVERIFY(!QTest::qWaitFor([&]() { return !changes.isEmpty(); }, 400));
    QVERIFY(play->isChecked());
    viewer.append_images({paths[1]});
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::slideshow_passes_failures_and_movies()
{
    const QStringList paths = {dir_.filePath("missing.png"), write_file("header.gif", animated_gif().left(kGifHeaderBytes)),
                               write_file("animated.gif", animated_gif()), write_image("a.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QStringList left_titles;
    connect(&viewer, &image_viewer_window::current_image_changed, &viewer, [&]() { left_titles.append(viewer.windowTitle()); });
    find_action(viewer, "幻灯片")->trigger();
    QTRY_VERIFY(is_displaying(viewer, paths[3]));
    QCOMPARE(left_titles.size(), 3);
    QCOMPARE(left_titles[0], QString("加载图片失败"));
    QCOMPARE(left_titles[1], QString("加载图片失败"));
    QVERIFY(left_titles[2].startsWith(displayed_name(paths[2])));
}

void viewer_test::orientation_follows_screen_data()
{
    // 四个字母依次为屏幕左上、右上、左下、右下象限的颜色，原图为 RGBY。
    QTest::addColumn<QStringList>("steps");
    QTest::addColumn<QString>("corners");
    QTest::newRow("right") << QStringList{"右转"} << "BRYG";
    QTest::newRow("left") << QStringList{"左转"} << "GYRB";
    QTest::newRow("horizontal") << QStringList{"水平翻转"} << "GRYB";
    QTest::newRow("vertical") << QStringList{"垂直翻转"} << "BYRG";
    QTest::newRow("horizontal-right") << QStringList{"水平翻转", "右转"} << "YGBR";
    QTest::newRow("horizontal-left") << QStringList{"水平翻转", "左转"} << "RBGY";
    QTest::newRow("vertical-right") << QStringList{"垂直翻转", "右转"} << "RBGY";
    QTest::newRow("right-horizontal") << QStringList{"右转", "水平翻转"} << "RBGY";
    QTest::newRow("mixed") << QStringList{"水平翻转", "右转", "右转", "垂直翻转"} << "RGBY";
    QTest::newRow("full-turn") << QStringList{"右转", "右转", "右转", "右转"} << "RGBY";
    const QStringList commands{"右转", "左转", "水平翻转", "垂直翻转"};
    const int corners[][4] = {{2, 0, 3, 1}, {1, 3, 0, 2}, {1, 0, 3, 2}, {2, 3, 0, 1}};
    QRandomGenerator random(371);
    for (int length = 1; length <= 24; ++length)
    {
        QStringList steps;
        QString expected = "RGBY";
        for (int i = 0; i < length; ++i)
        {
            const int command = random.bounded(4);
            steps.append(commands[command]);
            const QString previous = expected;
            for (int j = 0; j < 4; ++j) { expected[j] = previous[corners[command][j]]; }
        }
        QTest::newRow(qPrintable(QString("generated-%1").arg(length))) << steps << expected;
    }
}

void viewer_test::orientation_follows_screen()
{
    QFETCH(QStringList, steps);
    QFETCH(QString, corners);
    const QHash<QChar, QColor> colors = {{'R', Qt::red}, {'G', Qt::green}, {'B', Qt::blue}, {'Y', Qt::yellow}};
    QImage image(80, 40, QImage::Format_RGB32);
    QPainter source(&image);
    source.fillRect(0, 0, 40, 20, colors['R']);
    source.fillRect(40, 0, 40, 20, colors['G']);
    source.fillRect(0, 20, 40, 20, colors['B']);
    source.fillRect(40, 20, 40, 20, colors['Y']);
    source.end();
    const QString path = dir_.filePath("corners.png");
    QVERIFY(image.save(path));

    image_viewer_window viewer;
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    for (const QString& step : steps)
    {
        find_action(viewer, step)->trigger();
    }
    auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    const bool swapped = (steps.count("右转") + steps.count("左转")) % 2 != 0;
    QCOMPARE(scene->sceneRect().size().toSize(), swapped ? QSize(40, 80) : QSize(80, 40));
    QImage screen(80, 80, QImage::Format_RGB32);
    QPainter painter(&screen);
    scene->render(&painter, screen.rect(), scene->sceneRect(), Qt::IgnoreAspectRatio);
    painter.end();
    const QList<QPoint> points = {{20, 20}, {60, 20}, {20, 60}, {60, 60}};
    for (int i = 0; i < points.size(); ++i)
    {
        QCOMPARE(screen.pixelColor(points[i]), colors[corners[i]]);
    }
}

void viewer_test::title_keeps_percent_in_name()
{
    const QString image = write_image("a%2b%5c%1.png");
    const QString movie = write_file("a%2b%5c%1.gif", animated_gif());
    image_viewer_window viewer;
    viewer.set_image_list({image, movie});
    viewer.set_image_path(image);
    QTRY_COMPARE(viewer.windowTitle(), QString("Viewer - a%2b%5c%1.png (40x20) [1/2]"));
    viewer.set_image_path(movie);
    QTRY_COMPARE(viewer.windowTitle(), QString("Viewer - a%2b%5c%1.gif (2x2) [2/2]"));
}

void viewer_test::generated_list_changes()
{
    image_viewer_window viewer;
    const pool_blocker blocker;
    QRandomGenerator random(371);
    QStringList list;
    for (int i = 0; i < 80; ++i) { list.append(QString("/missing/%1.png").arg(i)); }
    viewer.set_image_list(list);
    viewer.set_image_path(list.first());
    auto* position = viewer.findChild<QLabel*>("preview_position");
    QVERIFY(position);
    int current = 0;
    for (int step = 0; step < 512; ++step)
    {
        constexpr Qt::Key keys[] = {Qt::Key_Left, Qt::Key_Right, Qt::Key_Home, Qt::Key_End};
        const int action = random.bounded(6);
        if (action < 4)
        {
            const int last = static_cast<int>(list.size()) - 1;
            const int targets[] = {std::max(0, current - 1), std::min(last, current + 1), 0, last};
            current = targets[action];
            QTest::keyClick(&viewer, keys[action]);
        }
        else if (action == 4)
        {
            list.append(QString("/missing/new-%1.png").arg(step));
            viewer.append_images({list.last()});
        }
        else if (list.size() > 1)
        {
            const auto path = list.at(current);
            viewer.remove_image_path(list.takeAt(random.bounded(static_cast<int>(list.size()))));
            const auto remaining = list.indexOf(path);
            current = remaining >= 0 ? static_cast<int>(remaining) : std::min(current, static_cast<int>(list.size()) - 1);
        }
        QCOMPARE(viewer.current_image_path(), list.at(current));
        QCOMPARE(position->text(), QString("%1 / %2").arg(current + 1).arg(list.size()));
    }
}

void viewer_test::title_tracks_list_changes()
{
    const QString path = write_image("a.png");
    image_viewer_window viewer;
    viewer.set_image_list({path});
    viewer.set_image_path(path);
    QTRY_COMPARE(viewer.windowTitle(), QString("Viewer - a.png (40x20) [1/1]"));
    viewer.append_images({"/missing/b.png", "/missing/c.png"});
    QCOMPARE(viewer.windowTitle(), QString("Viewer - a.png (40x20) [1/3]"));
    viewer.set_image_list({"/missing/b.png", path});
    QCOMPARE(viewer.windowTitle(), QString("Viewer - a.png (40x20) [2/2]"));
    viewer.remove_image_path("/missing/b.png");
    QCOMPARE(viewer.windowTitle(), QString("Viewer - a.png (40x20) [1/1]"));
}

void viewer_test::slow_decode_shows_loading_hint()
{
    const QString path = write_image("slow.png");
    image_viewer_window viewer;
    viewer.show();
    const auto* label = viewer.findChild<QLabel*>("status_image_info");
    {
        const pool_blocker blocker;
        viewer.set_image_path(path);
        QCOMPARE(label->text(), QString());
        QTRY_COMPARE(label->text(), QString("正在打开 slow.png…"));
    }
    QTRY_VERIFY(is_displaying(viewer, path));
    QVERIFY(label->text().startsWith("slow.png | PNG"));

    // 失败和关闭后都不能残留提示。
    viewer.set_image_path("/missing/a.png");
    QTRY_VERIFY(is_showing_failure(viewer));
    viewer.set_image_path(path);
    viewer.close();
    QTest::qWait(300);
    QCOMPARE(label->text(), QString());
}

void viewer_test::loading_thumbnail_lifetime()
{
    const auto still = write_image("slow.png", {640, 320});
    const auto movie = write_file("movie.gif", animated_gif());
    const auto broken = write_file("corrupt.png", "broken");
    QPixmap thumbnail(80, 40);
    thumbnail.fill(Qt::red);
    bool available = false;
    image_viewer_window viewer(nullptr, [&](const QString&, qsizetype, image_version)
    {
        return available ? gallery_thumbnail{thumbnail, {640, 320}} : gallery_thumbnail{};
    });
    viewer.show();
    const auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    pool_blocker pending;
    viewer.open_from_list({still, movie}, 0);
    QVERIFY(scene->items().isEmpty());
    available = true;
    QTRY_COMPARE(scene->items().size(), 1);
    auto* play = find_action(viewer, "幻灯片");
    play->trigger();
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != still; }, 300));
    play->trigger();
    viewer.set_image_path(movie);
    QTRY_VERIFY(is_displaying(viewer, movie));
    QVERIFY(viewer.windowTitle().contains("movie.gif (2x2)"));

    viewer.set_image_path(still);
    QCOMPARE(scene->items().size(), 1);
    QVERIFY(viewer.close());
    QVERIFY(scene->items().isEmpty());
    viewer.show();
    viewer.set_image_path(broken);
    QCOMPARE(scene->items().size(), 1);
    pending.unblock();
    QTRY_VERIFY(is_showing_failure(viewer));
}

// 这两项测试等首帧就绪后再提供列表，避免预取在阻塞解码线程前完成。
void viewer_test::navigation_holds_only_the_last_displayed_frame()
{
    const QStringList paths = {write_image("first.png", {80, 40}), write_image("next.png"), write_image("last.png")};
    image_viewer_window viewer;
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    viewer.set_image_list(paths);
    const auto* view = viewer.findChild<QGraphicsView*>();
    const auto* scene = view->scene();
    const auto before = view->transform();
    const auto* trash = find_action(viewer, "移到回收站");
    pool_blocker pending;
    QTest::keyClick(&viewer, Qt::Key_End);
    QCOMPARE(viewer.current_image_path(), paths[2]);
    QCOMPARE(scene->items().size(), 1);
    QVERIFY(!trash->isEnabled());
    find_action(viewer, "右转")->trigger();
    find_action(viewer, "放大")->trigger();
    QCOMPARE(scene->items().first()->sceneBoundingRect().size(), QSizeF(80, 40));
    QCOMPARE(view->transform(), before);

    QTest::keyClick(&viewer, Qt::Key_Left);
    QCOMPARE(scene->items().size(), 1);
    auto* play = find_action(viewer, "幻灯片");
    play->trigger();
    QTRY_VERIFY(scene->items().isEmpty());
    QCOMPARE(viewer.current_image_path(), paths[1]);
    play->trigger();
    pending.unblock();
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    QCOMPARE(scene->items().first()->sceneBoundingRect().size(), QSizeF(40, 20));
    QVERIFY(trash->isEnabled());
}

void viewer_test::navigation_replaces_the_previous_frame_with_a_thumbnail()
{
    const QStringList paths = {write_image("first.png"), write_image("second.png", {80, 40}), write_image("last.png")};
    QPixmap thumbnail(20, 10);
    thumbnail.fill(Qt::red);
    image_viewer_window viewer(nullptr, [&](const QString&, qsizetype index, image_version)
    {
        return index == 1 ? gallery_thumbnail{thumbnail, {80, 40}} : gallery_thumbnail{};
    });
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    viewer.set_image_list(paths);
    const auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    const pool_blocker pending;
    QTest::keyClick(&viewer, Qt::Key_Right);
    QCOMPARE(scene->items().size(), 1);
    const auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(scene->items().first());
    QVERIFY(item);
    QCOMPARE(item->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
    QTest::keyClick(&viewer, Qt::Key_Home);
    QVERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_End);
    QCOMPARE(scene->items().size(), 1);
    viewer.remove_image_path(paths[0]);
    QVERIFY(scene->items().isEmpty());
}

void viewer_test::preview_cache_evicts_by_bytes()
{
    const auto decode = [this](const QString& name, int width)
    {
        preview_result result(write_image(name, {width, 100}));
        result.image = load_image_file(result.source.filePath()).first;
        return preview_frame(std::move(result));
    };
    const auto first = decode("first.png", 100);
    const auto second = decode("second.png", 100);
    const auto third = decode("third.png", 150);
    const auto oversized = decode("oversized.png", 500);
    preview_cache cache(110 * 1024);
    cache.insert_decoded(first);
    cache.insert_decoded(second);
    QVERIFY(cache.find(first.path));
    cache.insert_decoded(third);
    QVERIFY(!cache.find(second.path));
    QVERIFY(cache.find(first.path));
    QVERIFY(cache.find(third.path));
    cache.insert_decoded(oversized);
    QVERIFY(!cache.find(oversized.path));
    QVERIFY(cache.find(first.path));

    const preview_frame missing{preview_result(dir_.filePath("absent.png"))};
    cache.insert_decoded(missing);
    QVERIFY(!cache.find(missing.path));
}

QStringList viewer_test::fill_history(preview_controller& previews, int count) const
{
    QStringList paths;
    QImage pixels(1920, 1536, QImage::Format_RGB32);
    pixels.fill(Qt::green);
    for (int i = 0; i < count; ++i)
    {
        paths.append(write_image(QString("history-%1.png").arg(i)));
        preview_result result(paths.last());
        result.image = pixels;
        previews.insert(preview_frame(std::move(result)));
    }
    return paths;
}

void viewer_test::large_png_reserves_space_before_decode()
{
    auto pipeline = std::make_shared<image_pipeline>();
    preview_controller previews(pipeline);
    const auto paths = fill_history(previews, 5);
    const QSize size(3072, 4096);
    const auto path = write_image("large.png", size);
    preview_result request(path);
    QImageReader reader(path);
    QCOMPARE(pipeline->inspect(reader, path, request.version).size, size);
    auto changed = request.version;
    ++changed.seconds;
    QVERIFY(pipeline->cached_header(path, changed).size.isEmpty());

    QVERIFY(previews.find(paths.last(), {}));
    auto pending = previews.load(std::move(request), {800, 600});
    QVERIFY(!previews.find(paths.first(), {}));
    QVERIFY(previews.find(paths.last(), {}));
    QCOMPARE(pending.takeResult().image.size(), size);
}

void viewer_test::preview_history_shrinks_while_idle()
{
    preview_controller previews(nullptr);
    const auto paths = fill_history(previews, 6);
    QVERIFY(!previews.find(paths.first(), {}));
    QVERIFY(previews.find(paths.at(4), {}));
    QVERIFY(previews.find(paths.last(), {}));
    previews.release_idle(true, {});
    QVERIFY(!previews.find(paths.at(4), {}));
    QVERIFY(previews.find(paths.last(), {}));
}

void viewer_test::preview_cache_preserves_high_depth_transparency()
{
    const auto path = dir_.filePath("high-depth.png");
    QImage pixels(127, 100, QImage::Format_RGBA64);
    pixels.fill(QColor::fromRgba64(12345, 34567, 54321, 41000));
    pixels.setPixelColor(0, 0, Qt::transparent);
    QVERIFY(pixels.save(path));

    preview_result result(path);
    result.image = load_image_file(path).first;
    QCOMPARE(result.image.depth(), 64);
    const auto expected = QPixmap::fromImage(result.image).toImage();
    preview_cache cache(expected.sizeInBytes() + 4096);
    cache.insert_decoded(preview_frame(std::move(result)));
    const auto* cached = cache.find(path);
    QVERIFY(cached);
    QCOMPARE(cached->pixmap.toImage(), expected);
}

void viewer_test::clearing_preview_cache_preserves_shared_pixels()
{
    const auto image_path = write_image("shared-image.png", {1440, 810});
    const auto pixmap_path = write_image("shared-pixmap.png", {1440, 810});
    preview_cache cache(16 * 1024 * 1024);
    for (const auto& path : {image_path, pixmap_path})
    {
        preview_result result(path);
        result.image = load_image_file(path).first;
        cache.insert_decoded(preview_frame(std::move(result)));
    }
    const auto* first = cache.find(image_path);
    const auto* second = cache.find(pixmap_path);
    QVERIFY(first && second);
    const QImage image = first->pixmap.toImage();
    const QPixmap pixmap = second->pixmap;
    const QImage expected = image.copy();

    cache.clear();
    QVERIFY(!cache.contains(image_path));
    QVERIFY(!cache.contains(pixmap_path));
    QCOMPARE(image, expected);
    QCOMPARE(pixmap.toImage(), expected);
}

void viewer_test::cancelled_decode_does_not_return_partial_pixels()
{
    const QSize size(512, 512);
    const auto path = write_image("interrupt.bmp", size);
    QVERIFY(!path.isEmpty());
    int polls = 0;
    const auto [image, error] = load_image_file(path, 0, [&polls]() { return ++polls >= 8; });
    QVERIFY(image.isNull());
    QVERIFY(error.isEmpty());

    const auto [complete, retry_error] = load_image_file(path, 0, []() { return false; });
    QVERIFY(retry_error.isEmpty());
    QCOMPARE(complete.size(), size);
    QCOMPARE(complete.pixelColor(511, 511), QColor(Qt::blue));
}

void viewer_test::rapid_navigation_reopens_cancelled_images()
{
    const auto first = write_image("first.png");
    const auto second = write_image("second.png");
    const auto last = write_image("last.png");
    for (const auto& target : {first, second, last})
    {
        image_viewer_window viewer;
        pool_blocker pending;
        viewer.set_image_path(first);
        viewer.set_image_path(second);
        viewer.set_image_path(last);
        viewer.set_image_path(target);
        pending.unblock();
        QTRY_VERIFY(is_displaying(viewer, target));
        QVERIFY(image_workers()->waitForDone(5000));
        QCoreApplication::sendPostedEvents();
        QVERIFY(is_displaying(viewer, target));
    }
}

void viewer_test::repeat_preview_while_decode_pending()
{
    const auto first = write_image("cached.png", {80, 40});
    const auto second = write_image("pending.png");
    image_viewer_window viewer;
    viewer.set_image_path(first);
    QTRY_VERIFY(is_displaying(viewer, first));
    const auto* info = viewer.findChild<QLabel*>("status_image_info");
    const auto original_status = info->text();
    {
        const pool_blocker blocker;
        viewer.set_image_path(second);
        viewer.set_image_path(first);
        QVERIFY(is_displaying(viewer, first));
        QCOMPARE(info->text(), original_status);
    }
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    QVERIFY(is_displaying(viewer, first));

    const auto modified = QFileInfo(first).lastModified();
    QCOMPARE(write_image("cached.png", {20, 80}), first);
    QFile file(first);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(modified, QFileDevice::FileModificationTime));
    file.close();
    viewer.set_image_path(first);
    QTRY_VERIFY(viewer.windowTitle().contains("cached.png (20x80)"));
}

void viewer_test::prefetch_follows_navigation()
{
    const QStringList paths = {write_image("prev.png"), write_image("center.png"), write_image("next.png")};
    for (const int step : {1, -1})
    {
        image_viewer_window viewer;
        viewer.open_from_list(paths, 1 - step);
        QTRY_VERIFY(is_displaying(viewer, paths[1 - step]));
        const auto key = step > 0 ? Qt::Key_Right : Qt::Key_Left;
        QVERIFY(image_workers()->waitForDone(5000));
        QCoreApplication::sendPostedEvents();
        {
            const pool_blocker blocker;
            QTest::keyClick(&viewer, key);
            QVERIFY(is_displaying(viewer, paths[1]));
        }
        QVERIFY(image_workers()->waitForDone(5000));
        QCoreApplication::sendPostedEvents();
        const pool_blocker blocker;
        QTest::keyClick(&viewer, key);
        QVERIFY(is_displaying(viewer, paths[1 + step]));
    }
}

void viewer_test::prefetch_respects_pixel_depth()
{
    const auto path = dir_.filePath("prefetch-depth.png");
    QImage pixels(127, 100, QImage::Format_RGBA64);
    pixels.fill(QColor::fromRgba64(12345, 34567, 54321, 41000));
    QVERIFY(pixels.save(path));
    const auto budget = pixels.sizeInBytes();
    const auto [image, error] = load_image_file(path, budget);
    QVERIFY(error.isEmpty());
    QCOMPARE(image, pixels);

    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadWrite));
    const auto start = file.readAll().indexOf("IDAT");
    QVERIFY(start > 0);
    QVERIFY(file.resize(start + 4));
    file.close();
    const auto [skipped, reason] = load_image_file(path, budget - 1);
    QVERIFY(skipped.isNull());
    QVERIFY(reason.isEmpty());
    QVERIFY(!load_image_file(path).second.isEmpty());
}

void viewer_test::prefetch_rechecks_file()
{
    const QStringList paths = {write_image("left.png"), write_image("middle.png"), write_image("right.png")};
    image_viewer_window viewer;
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    QVERIFY(image_workers()->waitForDone(5000));
    QCOMPARE(write_image("right.png", {120, 60}), paths[2]);
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(viewer.windowTitle().contains("right.png (120x60)"));
}

void viewer_test::close_discards_pending_prefetch()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.open_from_list(paths, 1);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    {
        const pool_blocker blocker;
        QTest::keyClick(&viewer, Qt::Key_Right);
        QVERIFY(is_displaying(viewer, paths[1]));
        QTest::keyClick(&viewer, Qt::Key_Right);
        QCOMPARE(viewer.current_image_path(), paths[2]);
        QVERIFY(viewer.close());
    }
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    QVERIFY(viewer.current_image_path().isEmpty());
    QVERIFY(viewer.findChild<QGraphicsView*>()->scene()->items().isEmpty());
    {
        const pool_blocker blocker;
        viewer.set_image_path(paths[2]);
        QVERIFY(!is_displaying(viewer, paths[2]));
    }
    QTRY_VERIFY(is_displaying(viewer, paths[2]));
}

void viewer_test::idle_release_keeps_neighbours()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    wait_for_decodes();
    release_idle_memory(viewer);

    const pool_blocker pending;
    QTest::keyClick(&viewer, Qt::Key_Right);
    QVERIFY(is_displaying(viewer, paths[2]));
    QTest::keyClick(&viewer, Qt::Key_Left);
    QVERIFY(is_displaying(viewer, paths[1]));
    QTest::keyClick(&viewer, Qt::Key_Left);
    QVERIFY(is_displaying(viewer, paths[0]));
}

void viewer_test::minimized_release_restores_prefetch()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    wait_for_decodes();
    const auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(viewer.findChild<QGraphicsView*>()->scene()->items().first());
    const auto pixels = item->pixmap().toImage();

    viewer.showMinimized();
    release_idle_memory(viewer);
    QVERIFY(is_displaying(viewer, paths[1]));
    QCOMPARE(item->pixmap().toImage(), pixels);
    viewer.showNormal();
    wait_for_decodes();
    {
        const pool_blocker pending;
        QTest::keyClick(&viewer, Qt::Key_Right);
        QVERIFY(is_displaying(viewer, paths[2]));
        QTest::keyClick(&viewer, Qt::Key_Home);
        QVERIFY(is_displaying(viewer, paths[0]));
    }
}

void viewer_test::minimized_backtrack_data()
{
    QTest::addColumn<QString>("action");
    QTest::newRow("unchanged") << QString("keep");
    QTest::newRow("replaced") << QString("replace");
    QTest::newRow("cleared") << QString("clear");
    QTest::newRow("over-budget") << QString("large");
}

void viewer_test::minimized_backtrack()
{
    QFETCH(QString, action);
    const auto size = action == "large" ? QSize(2049, 1024) : QSize(90, 60);
    const QStringList paths = {write_image("back.png", size), write_image("current.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    wait_for_decodes();
    viewer.showMinimized();
    release_idle_memory(viewer);
    if (action == "replace") { QCOMPARE(write_image("back.png", {128, 96}), paths[0]); }
    if (action == "clear") { viewer.clear_preview_cache(); }
    viewer.showNormal();
    wait_for_decodes();
    {
        const pool_blocker pending;
        QTest::keyClick(&viewer, Qt::Key_Left);
        QCOMPARE(is_displaying(viewer, paths[0]), action == "keep");
    }
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    if (action == "replace") { QVERIFY(viewer.windowTitle().contains("(128x96)")); }
}

void viewer_test::minimized_window_pauses_movie()
{
    const auto path = write_file("loop.gif", animated_gif());
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list({path}, 0);
    QTRY_VERIFY(is_displaying(viewer, path));
    const auto* movie = viewer.findChild<QMovie*>();
    QCOMPARE(movie->state(), QMovie::Running);
    viewer.showMinimized();
    QCOMPARE(movie->state(), QMovie::Paused);
    viewer.showNormal();
    QCOMPARE(movie->state(), QMovie::Running);
    QSignalSpy frames(movie, &QMovie::frameChanged);
    QTRY_VERIFY(frames.count() >= 2);
}

void viewer_test::minimized_window_keeps_finished_movie_stopped()
{
    // 去掉循环扩展块后动画只播放一次。
    constexpr int kLoopExtensionBytes = 19;
    const auto path = write_file("once.gif", animated_gif().remove(kGifHeaderBytes, kLoopExtensionBytes));
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list({path}, 0);
    QTRY_VERIFY(is_displaying(viewer, path));
    const auto* movie = viewer.findChild<QMovie*>();
    QTRY_COMPARE(movie->state(), QMovie::NotRunning);
    viewer.showMinimized();
    viewer.showNormal();
    QCOMPARE(movie->state(), QMovie::NotRunning);
    QVERIFY(is_displaying(viewer, path));
}

void viewer_test::minimized_window_pauses_slideshow()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    viewer.showMinimized();
    find_action(viewer, "幻灯片")->trigger();
    QTest::qWait(300);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    viewer.showNormal();
    QTRY_COMPARE(viewer.current_image_path(), paths[1]);
}

void viewer_test::failure_text_follows_theme()
{
    const QPalette saved = QApplication::palette();
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_path("/missing/a.png");
    QTRY_VERIFY(is_showing_failure(viewer));
    const auto* text = qgraphicsitem_cast<QGraphicsTextItem*>(viewer.findChild<QGraphicsView*>()->scene()->items().first());
    for (const QColor& color : {QColor("#e6ecf5"), QColor("#28374a")})
    {
        QPalette palette = saved;
        palette.setColor(QPalette::Text, color);
        QApplication::setPalette(palette);
        QTRY_COMPARE(text->defaultTextColor(), color);
    }
    QApplication::setPalette(saved);
}

void viewer_test::broken_gif_reports_failure()
{
    const QString broken = write_file("header.gif", animated_gif().left(kGifHeaderBytes));
    const QString image = write_image("a.png");
    image_viewer_window viewer;
    viewer.set_image_path(broken);
    QTRY_VERIFY(is_showing_failure(viewer));
    viewer.set_image_path(image);
    QTRY_VERIFY(is_displaying(viewer, image));
    // 前一张仍在解码时切到损坏动图。
    viewer.set_image_path(image);
    viewer.set_image_path(broken);
    QTRY_VERIFY(is_showing_failure(viewer));
}

void viewer_test::partial_gif_is_displayed()
{
    const QString path = write_file("partial.gif", animated_gif().left(kGifFirstFrameBytes));
    image_viewer_window viewer;
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    QVERIFY(!QTest::qWaitFor([&]() { return !is_displaying(viewer, path); }, 400));
}

void viewer_test::full_screen_restores_state_data()
{
    QTest::addColumn<bool>("maximized");
    QTest::addColumn<int>("exit_key");
    QTest::newRow("maximized-menu") << true << 0;
    QTest::newRow("maximized-f") << true << int(Qt::Key_F);
    QTest::newRow("maximized-escape") << true << int(Qt::Key_Escape);
    QTest::newRow("normal-menu") << false << 0;
    QTest::newRow("normal-escape") << false << int(Qt::Key_Escape);
}

void viewer_test::full_screen_restores_state()
{
    QFETCH(bool, maximized);
    QFETCH(int, exit_key);
    image_viewer_window viewer;
    if (maximized)
    {
        viewer.showMaximized();
    }
    else
    {
        viewer.showNormal();
    }
    QTRY_COMPARE(viewer.isMaximized(), maximized);
    auto* full_screen = find_action(viewer, "全屏");
    full_screen->trigger();
    QTRY_VERIFY(viewer.isFullScreen());
    QVERIFY(full_screen->isChecked());
    if (exit_key == 0)
    {
        full_screen->trigger();
    }
    else
    {
        QTest::keyClick(viewer.findChild<QGraphicsView*>(), static_cast<Qt::Key>(exit_key));
    }
    QTRY_VERIFY(!viewer.isFullScreen());
    QTRY_COMPARE(viewer.isMaximized(), maximized);
    QVERIFY(viewer.isVisible());
    QVERIFY(!full_screen->isChecked());
}

void viewer_test::full_screen_action_follows_window()
{
    image_viewer_window viewer;
    viewer.show();
    const auto* full_screen = find_action(viewer, "全屏");
    // 不经过菜单动作，模拟窗口管理器或系统改变状态。
    viewer.showFullScreen();
    QTRY_VERIFY(viewer.isFullScreen());
    QVERIFY(full_screen->isChecked());
    viewer.showNormal();
    QTRY_VERIFY(!viewer.isFullScreen());
    QVERIFY(!full_screen->isChecked());
}

void viewer_test::slideshow_ignores_invalid_interval_data()
{
    QTest::addColumn<int>("interval_ms");
    QTest::newRow("zero") << 0;
    QTest::newRow("negative") << -5;
    QTest::newRow("huge") << std::numeric_limits<int>::max();
}

void viewer_test::slideshow_ignores_invalid_interval()
{
    QFETCH(int, interval_ms);
    set_slideshow(interval_ms, false);
    const QStringList paths = {write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    find_action(viewer, "幻灯片")->trigger();
    // 退回默认的 3 秒：一秒内不翻页，之后正常翻页。
    QVERIFY(!QTest::qWaitFor([&]() { return viewer.current_image_path() != paths[0]; }, 1000));
    QTRY_COMPARE_WITH_TIMEOUT(viewer.current_image_path(), paths[1], 4000);
}

void viewer_test::jpeg_preview_preserves_size_and_detail()
{
    QFile file(write_image("landscape.jpg", {4097, 2049}));
    QVERIFY(file.open(QIODevice::ReadOnly));
    const auto orientation = QByteArray::fromHex("ffe1002245786966000049492a0008000000010012010300010000000600000000000000");
    const auto path = write_file("portrait.jpg", file.readAll().insert(2, orientation));
    image_viewer_window viewer;
    viewer.resize(720, 680);
    viewer.set_image_path(path);
    viewer.show();
    QTRY_VERIFY(is_displaying(viewer, path));
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    auto* view = viewer.findChild<QGraphicsView*>();
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    const QSize size(2049, 4097);
    QCOMPARE(view->sceneRect().size().toSize(), size);
    QVERIFY(viewer.windowTitle().contains("2049x4097"));
    QVERIFY(viewer.findChild<QLabel*>("status_image_info")->text().contains("2049x4097"));
    QVERIFY(item->pixmap().width() < size.width());
    QVERIFY(item->pixmap().height() >= size.height() * view->transform().m11() * view->devicePixelRatioF());
    QMetaObject::invokeMethod(&viewer, "rotate_right");
    QCOMPARE(view->sceneRect().size().toSize(), size.transposed());
    pool_blocker pending;
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QCOMPARE(view->transform().m11(), 1.0);
    const auto center = view->mapToScene(view->viewport()->rect().center());
    pending.unblock();
    QTRY_COMPARE(item->pixmap().size(), size);
    QCOMPARE(view->mapToScene(view->viewport()->rect().center()), center);
    QCOMPARE(view->sceneRect().size().toSize(), size.transposed());
    QCOMPARE(item->pixmap().toImage(), load_image_file(path).first);
}

void viewer_test::jpeg_prefetch_tracks_navigation_and_zoom()
{
    const QStringList paths = {write_image("start.png"), write_image("middle.png"), write_image("tall.jpg", {768, 8192})};
    image_viewer_window viewer;
    viewer.resize(960, 560);
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    auto* view = viewer.findChild<QGraphicsView*>();
    {
        const pool_blocker pending;
        QTest::keyClick(&viewer, Qt::Key_Right);
        QVERIFY(is_displaying(viewer, paths[2]));
        QCOMPARE(view->sceneRect().size().toSize(), QSize(768, 8192));
        QMetaObject::invokeMethod(&viewer, "set_fit_width_mode");
        QTest::keyClick(&viewer, Qt::Key_Left);
        QVERIFY(is_displaying(viewer, paths[1]));
    }
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    QCOMPARE(view->sceneRect().size().toSize(), QSize(40, 20));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[2]));
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    QTRY_COMPARE(item->pixmap().size(), QSize(768, 8192));
}

void viewer_test::jpeg_resize_rechecks_file_version()
{
    const auto path = write_image("resize.jpg", {4096, 2048});
    image_viewer_window viewer;
    viewer.resize(700, 500);
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    {
        const pool_blocker pending;
        viewer.resize(1700, 1000);
        QCOMPARE(write_image("resize.jpg", {160, 90}), path);
    }
    QTRY_VERIFY(viewer.windowTitle().contains("160x90"));
    QCOMPARE(view->sceneRect().size().toSize(), QSize(160, 90));
    QCOMPARE(view->transform().m11(), 1.0);
}

void viewer_test::jpeg_zoom_decodes_only_needed_detail()
{
    QFile file(write_image("zoom.jpg", {4097, 2049}));
    QVERIFY(file.open(QIODevice::ReadOnly));
    const auto orientation = QByteArray::fromHex("ffe1002245786966000049492a0008000000010012010300010000000600000000000000");
    const auto path = write_file("zoom-portrait.jpg", file.readAll().insert(2, orientation));
    const QSize size(2049, 4097);
    image_viewer_window viewer;
    viewer.resize(QSize(400, 500) / viewer.devicePixelRatioF());
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    QCOMPARE(item->pixmap().size(), size / 8);
    QMetaObject::invokeMethod(&viewer, "rotate_right");
    for (const int divisor : {4, 2, 1})
    {
        const QSize previous = item->pixmap().size();
        QPointF center;
        {
            const pool_blocker pending;
            while (previous.width() >= size.width() * view->transform().m11() * view->devicePixelRatioF())
            {
                QMetaObject::invokeMethod(&viewer, "zoom_in");
            }
            QCoreApplication::processEvents();
            center = view->mapToScene(view->viewport()->rect().center());
            QCOMPARE(item->pixmap().size(), previous);
        }
        const QSize expected(divisor == 1 ? size : QSize(4097 / divisor, 2049 / divisor).transposed());
        QTRY_COMPARE(item->pixmap().size(), expected);
        QCOMPARE(view->mapToScene(view->viewport()->rect().center()), center);
        QCOMPARE(view->sceneRect().size().toSize(), size.transposed());
        QCOMPARE(item->sceneBoundingRect().size().toSize(), size.transposed());
    }
    QCOMPARE(item->pixmap().toImage(), load_image_file(path).first);
}

void viewer_test::jpeg_fit_width_decodes_to_viewport()
{
    const auto path = write_image("column.jpg", {2000, 6000});
    image_viewer_window viewer;
    viewer.resize(QSize(460, 500) / viewer.devicePixelRatioF());
    viewer.show();
    QMetaObject::invokeMethod(&viewer, "set_fit_width_mode");
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    QCOMPARE(item->pixmap().size(), QSize(500, 1500));
    QVERIFY(view->verticalScrollBar()->maximum() > 0);
    viewer.resize(QSize(900, 500) / viewer.devicePixelRatioF());
    QTRY_COMPARE(item->pixmap().size(), QSize(1000, 3000));
    QCOMPARE(view->sceneRect().size().toSize(), QSize(2000, 6000));
}

void viewer_test::jpeg_detail_survives_rapid_changes()
{
    const QStringList paths = {write_image("quick-a.jpg", {4096, 2048}), write_image("quick-b.jpg", {4096, 2048})};
    image_viewer_window viewer;
    viewer.resize(500, 500);
    viewer.show();
    viewer.open_from_list(paths, 0);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    auto* view = viewer.findChild<QGraphicsView*>();
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    {
        // 排队中的中间档位不能盖住随后请求的原图。
        const pool_blocker pending;
        QMetaObject::invokeMethod(&viewer, "zoom_in");
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        QCOMPARE(view->transform().m11(), 1.0);
    }
    QTRY_COMPARE(item->pixmap().size(), QSize(4096, 2048));
    QTest::keyClick(&viewer, Qt::Key_Right);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    {
        const pool_blocker pending;
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        QTest::keyClick(&viewer, Qt::Key_Left);
    }
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    QVERIFY(is_displaying(viewer, paths[0]));
    {
        const pool_blocker pending;
        QMetaObject::invokeMethod(&viewer, "zoom_in");
        QVERIFY(viewer.close());
    }
    QVERIFY(image_workers()->waitForDone(5000));
    QCoreApplication::sendPostedEvents();
    QVERIFY(view->scene()->items().isEmpty());
}

void viewer_test::large_detail_reclaims_and_resumes_prefetch()
{
    const QStringList paths = {write_image("start.png"), write_image("before.png"), write_image("huge.jpg", {8192, 5000}),
                               write_image("next.jpg", {4096, 2048})};
    const auto settle = []()
    {
        // 预取的完成回调可能再启动一次预取。
        for (int i = 0; i < 3; ++i)
        {
            QCoreApplication::processEvents();
            QVERIFY(image_workers()->waitForDone(5000));
        }
        QCoreApplication::processEvents();
    };
    QFile huge(paths[2]);
    QVERIFY(huge.open(QIODevice::ReadOnly));
    const bool tiled = jpeg_region_reader::supports(huge, {8192, 5000});
    for (const bool keep_detail : {true, false})
    {
        image_viewer_window viewer;
        viewer.resize(800, 600);
        viewer.show();
        viewer.open_from_list(paths, 0);
        QTRY_VERIFY(is_displaying(viewer, paths[0]));
        QTest::keyClick(&viewer, Qt::Key_Right);
        QTRY_VERIFY(is_displaying(viewer, paths[1]));
        settle();
        auto* view = viewer.findChild<QGraphicsView*>();
        {
            const pool_blocker pending;
            QTest::keyClick(&viewer, Qt::Key_Right);
            QVERIFY(is_displaying(viewer, paths[2]));
            QTest::mouseDClick(view->viewport(), Qt::LeftButton);
            if (!keep_detail) { QTest::mouseDClick(view->viewport(), Qt::LeftButton); }
        }
        settle();
        const auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().last());
        QCOMPARE(item->pixmap().size() == QSize(8192, 5000), keep_detail && !tiled);
        {
            const pool_blocker pending;
            QTest::keyClick(&viewer, Qt::Key_Right);
            // 整幅原图占满预算时放弃预取，取消放大后重新预取；分块显示不占满预算。
            QCOMPARE(is_displaying(viewer, paths[3]), !keep_detail || tiled);
        }
        QTRY_VERIFY(is_displaying(viewer, paths[3]));
    }
}

void viewer_test::jpeg_region_reader_matches_full_decode()
{
    const auto path = write_pattern_jpeg("region.jpg", {1203, 1501}, false);
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadOnly));
    if (!jpeg_region_reader::supports(file, QImageReader(path).size())) { QSKIP("未启用 libjpeg-turbo"); }
    QVERIFY(file.seek(0));
    const auto data = file.readAll();
    const auto full = load_image_file(path).first.convertToFormat(QImage::Format_RGB32);
    jpeg_region_reader reader(data, 1);
    QCOMPARE(reader.size(), full.size());
    QVERIFY(reader.skip(777));
    QList<QImage> tiles = {QImage(200, 300, QImage::Format_RGB32), QImage(91, 300, QImage::Format_RGB32)};
    QVERIFY(reader.read(tiles, {13, 1112}));
    QCOMPARE(reader.row(), 1077);
    QCOMPARE(tiles[0], full.copy(13, 777, 200, 300));
    QCOMPARE(tiles[1], full.copy(1112, 777, 91, 300));
    QVERIFY(!jpeg_region_reader(data.left(100), 1).is_valid());
    QFile progressive(write_pattern_jpeg("region-progressive.jpg", {64, 64}, true));
    QVERIFY(progressive.open(QIODevice::ReadOnly));
    QVERIFY(!jpeg_region_reader::supports(progressive, {64, 64}));
}

void viewer_test::jpeg_tiles_match_full_decode_data()
{
    QTest::addColumn<int>("exif_orientation");
    for (int value = 1; value <= 8; ++value) { QTest::addRow("%d", value) << value; }
}

void viewer_test::jpeg_tiles_match_full_decode()
{
    QFETCH(int, exif_orientation);
    const auto path = write_pattern_jpeg("tiles.jpg", {6007, 3001}, false, exif_orientation);
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadOnly));
    if (!jpeg_region_reader::supports(file, QImageReader(path).size())) { QSKIP("未启用 libjpeg-turbo"); }
    image_viewer_window viewer;
    viewer.resize(QSize(700, 600) / viewer.devicePixelRatioF());
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    const auto tiles = [&viewer]() { return tiles_item(viewer); };
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QCOMPARE(view->transform().m11(), 1.0);
    const auto full = load_image_file(path).first.convertToFormat(QImage::Format_RGB32);
    QCOMPARE(view->sceneRect().size().toSize(), full.size());
    for (const double position : {0.5, 1.0, 0.0})
    {
        for (auto* bar : {view->horizontalScrollBar(), view->verticalScrollBar()}) { bar->setValue(qRound(bar->maximum() * position)); }
        QCoreApplication::processEvents();
        QTRY_VERIFY(tiles() && tiles()->is_complete());
        QVERIFY(tiles()->tile_bytes() < full.sizeInBytes());
        const auto shown = view->viewport()->grab().toImage().convertToFormat(QImage::Format_RGB32);
        const int ratio = qRound(view->devicePixelRatioF());
        if (view->devicePixelRatioF() == ratio)
        {
            const auto expected = full.copy(QRect(view->mapToScene(QPoint()).toPoint(), view->viewport()->size()));
            QCOMPARE(shown.size(), expected.size() * ratio);
            // 整数倍屏幕上每个原图像素都应完整占据一格。
            for (int y = 0; y < shown.height(); ++y)
            {
                for (int x = 0; x < shown.width(); ++x)
                {
                    if (shown.pixel(x, y) != expected.pixel(x / ratio, y / ratio)) { QFAIL(qPrintable(QString("像素不同 %1,%2").arg(x).arg(y))); }
                }
            }
        }
    }
    // 回到适应窗口后底图足够清晰，不再保留图块。
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QVERIFY(!tiles());
    QVERIFY(is_displaying(viewer, path));
}

void viewer_test::jpeg_tiles_recheck_file_version()
{
    const auto path = write_pattern_jpeg("tiles-changed.jpg", {6007, 3001}, false);
    image_viewer_window viewer;
    viewer.resize(700, 600);
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    QCOMPARE(write_image("tiles-changed.jpg", {160, 90}), path);
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QTRY_VERIFY(viewer.windowTitle().contains("160x90"));
    QCOMPARE(view->sceneRect().size().toSize(), QSize(160, 90));
}

void viewer_test::jpeg_region_reader_rejects_bad_requests()
{
    const auto path = write_pattern_jpeg("bounds.jpg", {640, 480}, false);
    if (!tiles_supported(path)) { QSKIP("未启用 libjpeg-turbo"); }
    std::atomic<bool> stopped = false;
    const auto bytes = QFileInfo(path).size();
    const auto data = jpeg_region_reader::load(path, bytes, stopped);
    QCOMPARE(data.size(), bytes);
    QVERIFY(jpeg_region_reader::load(path, bytes - 1, stopped).isEmpty());
    QVERIFY(jpeg_region_reader::load(path, bytes + 1, stopped).isEmpty());
    QVERIFY(jpeg_region_reader::load(dir_.filePath("missing.jpg"), bytes, stopped).isEmpty());
    stopped = true;
    QVERIFY(jpeg_region_reader::load(path, bytes, stopped).isEmpty());
    stopped = false;

    jpeg_region_reader reader(data, 1);
    QVERIFY(!reader.skip(-1));
    QVERIFY(!reader.skip(481));
    QVERIFY(reader.skip(470));
    QList<QImage> tall = {QImage(64, 11, QImage::Format_RGB32)};
    QVERIFY(!reader.read(tall, {0}));
    QList<QImage> tiles = {QImage(64, 10, QImage::Format_RGB32)};
    QVERIFY(!reader.read(tiles, {577}));
    QVERIFY(!reader.read(tiles, {-1}));
    QVERIFY(!reader.read(tiles, {}));
    QCOMPARE(reader.row(), 470);
    QVERIFY(reader.read(tiles, {576}));
    QVERIFY(!reader.skip(1));

    // 稀疏扩展到上限之外，不需要真的写入这么多数据。
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.resize(jpeg_region_reader::kMaxFileBytes + 1));
    QVERIFY(!jpeg_region_reader::supports(file, {640, 480}));
    QVERIFY(jpeg_region_reader::load(path, file.size(), stopped).isEmpty());
}

void viewer_test::jpeg_tiles_stay_within_budget()
{
    const QSize size(8192, 5000);
    const auto path = write_image("budget.jpg", size);
    if (!tiles_supported(path)) { QSKIP("未启用 libjpeg-turbo"); }
    {
        jpeg_tiles_item item(path, image_version::read(path), size, {});
        QSignalSpy failures(&item, &jpeg_tiles_item::decode_failed);
        const auto check = [&item](const QRectF& area, int divisor)
        {
            QVERIFY(item.show_region(area, divisor));
            QTRY_VERIFY(item.is_complete());
            wait_for_decodes();
            QVERIFY(item.tile_bytes() <= jpeg_tiles_item::kMaxTileBytes);
        };
        check(QRectF(QPointF(), size), 2);
        // 两层叠加、单层可见范围超过常规缓存。
        check({0, 0, 4400, 4400}, 1);
        check({2570, 520, 4000, 4000}, 1);
        for (int y = 4000; y >= 0; y -= 500) { check({0, qreal(y), 1200, 800}, 1); }
        QVERIFY(!item.show_region(QRectF(QPointF(), size), 1));
        QVERIFY(item.tile_bytes() <= jpeg_tiles_item::kMaxTileBytes);
        QVERIFY(failures.isEmpty());
    }
    // 视口装不进预算时改用整图，之后滚动不再切回图块。
    image_viewer_window viewer;
    viewer.resize(QSize(6000, 4900) / viewer.devicePixelRatioF());
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    view->scale(1.0 / view->transform().m11() / view->devicePixelRatioF(), 1.0 / view->transform().m11() / view->devicePixelRatioF());
    QMetaObject::invokeMethod(&viewer, "zoom_in");
    QTRY_COMPARE(base_size(viewer), size);
    view->horizontalScrollBar()->setValue(0);
    wait_for_decodes();
    QVERIFY(is_displaying(viewer, path));
}

void viewer_test::jpeg_tiles_ignore_replaced_layer()
{
    const QStringList paths = {write_pattern_jpeg("layer-a.jpg", {6007, 3001}, false), write_pattern_jpeg("layer-b.jpg", {6007, 3001}, false)};
    if (!tiles_supported(paths[0])) { QSKIP("未启用 libjpeg-turbo"); }
    image_viewer_window viewer;
    viewer.resize(700, 600);
    viewer.show();
    auto* view = viewer.findChild<QGraphicsView*>();
    for (const int index : {1, 0})
    {
        viewer.open_from_list(paths, index);
        QTRY_VERIFY(is_displaying(viewer, paths[index]));
        wait_for_decodes();
    }
    for (const auto* signal : {"decode_failed", "source_changed"})
    {
        viewer.open_from_list(paths, 0);
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        QVERIFY(tiles_item(viewer));
        // 旧图层的信号已排队，切图后才送达。
        QVERIFY(QMetaObject::invokeMethod(tiles_item(viewer), signal));
        viewer.open_from_list(paths, 1);
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        const QPointer<jpeg_tiles_item> current = tiles_item(viewer);
        QVERIFY(current);
        QTRY_VERIFY(current && current->is_complete());
        QCOMPARE(tiles_item(viewer), current.data());
        QCOMPARE(viewer.current_image_index(), 1);
    }
    // 当前图层失败时退回整图。
    QVERIFY(QMetaObject::invokeMethod(tiles_item(viewer), "decode_failed"));
    QTRY_COMPARE(base_size(viewer), QSize(6007, 3001));
    QVERIFY(is_displaying(viewer, paths[1]));
}

void viewer_test::jpeg_tiles_pause_while_minimized()
{
    const auto path = write_pattern_jpeg("tiles-minimized.jpg", {6007, 3001}, false);
    if (!tiles_supported(path)) { QSKIP("未启用 libjpeg-turbo"); }
    image_viewer_window viewer;
    viewer.resize(700, 600);
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    wait_for_decodes();
    auto* view = viewer.findChild<QGraphicsView*>();
    {
        const pool_blocker pending;
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        QCoreApplication::processEvents();
        viewer.showMinimized();
    }
    wait_for_decodes();
    QVERIFY(tiles_item(viewer));
    QCOMPARE(tiles_item(viewer)->tile_bytes(), 0);
    release_idle_memory(viewer);
    QVERIFY(!tiles_item(viewer));
    viewer.showNormal();
    QTRY_VERIFY(tiles_item(viewer) && tiles_item(viewer)->is_complete());
    QCOMPARE(view->transform().m11(), 1.0);
    QVERIFY(viewer.close());
    QVERIFY(!tiles_item(viewer));
}

void viewer_test::jpeg_tiles_survive_viewer_destruction()
{
    const auto path = write_pattern_jpeg("tiles-destroyed.jpg", {6007, 3001}, false);
    if (!tiles_supported(path)) { QSKIP("未启用 libjpeg-turbo"); }
    // 分别在解码排队、解码完成但结果未送达、图块已显示时销毁；滚动位置非零，销毁视图会触发滚动信号。
    for (const int stage : {0, 1, 2})
    {
        auto viewer = std::make_unique<image_viewer_window>();
        viewer->resize(700, 600);
        viewer->show();
        viewer->set_image_path(path);
        QTRY_VERIFY(is_displaying(*viewer, path));
        wait_for_decodes();
        auto* view = viewer->findChild<QGraphicsView*>();
        pool_blocker pending;
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
        view->verticalScrollBar()->setValue(view->verticalScrollBar()->maximum());
        QCoreApplication::processEvents();
        QVERIFY(tiles_item(*viewer));
        if (stage > 0)
        {
            pending.unblock();
            QVERIFY(image_workers()->waitForDone(5000));
        }
        if (stage > 1) { QTRY_VERIFY(tiles_item(*viewer)->is_complete()); }
        viewer.reset();
        pending.unblock();
        wait_for_decodes();
    }
}

void viewer_test::preview_cache_makes_room_by_age()
{
    preview_cache cache(100 * 1024);
    QStringList paths;
    for (const auto* name : {"old.png", "recent.png"})
    {
        preview_result result(write_image(name, {100, 100}));
        result.image = load_image_file(result.source.filePath()).first;
        paths.append(result.source.filePath());
        cache.insert_decoded(preview_frame(std::move(result)));
    }
    cache.make_room(50 * 1024);
    QVERIFY(!cache.contains(paths[0]));
    QVERIFY(cache.contains(paths[1]));
    preview_result result(paths[0]);
    result.image = load_image_file(paths[0]).first;
    cache.insert_decoded(preview_frame(std::move(result)));
    QVERIFY(cache.contains(paths[0]) && cache.contains(paths[1]));
    cache.make_room(200 * 1024);
    QVERIFY(!cache.contains(paths[0]) && !cache.contains(paths[1]));
}

void viewer_test::jpeg_revisit_reuses_reduced_frame()
{
    const QStringList paths = {write_image("revisit-a.jpg", {4096, 2048}), write_image("revisit-b.jpg", {4096, 2048}),
                               write_image("revisit-c.jpg", {4096, 2048})};
    image_viewer_window viewer;
    viewer.resize(QSize(500, 500) / viewer.devicePixelRatioF());
    viewer.show();
    auto* view = viewer.findChild<QGraphicsView*>();
    const auto item = [view]() { return qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first()); };
    const auto settle = []()
    {
        QCoreApplication::processEvents();
        QVERIFY(image_workers()->waitForDone(5000));
        QCoreApplication::processEvents();
    };
    for (const auto& path : paths)
    {
        viewer.open_from_list(paths, paths.indexOf(path));
        QTRY_VERIFY(is_displaying(viewer, path));
        settle();
        QMetaObject::invokeMethod(&viewer, "rotate_right");
        QCOMPARE(view->sceneRect().size().toSize(), QSize(2048, 4096));
    }
    {
        const pool_blocker pending;
        viewer.open_from_list(paths, 0);
        QVERIFY(is_displaying(viewer, paths[0]));
        QCOMPARE(view->sceneRect().size().toSize(), QSize(4096, 2048));
        QVERIFY(item()->pixmap().width() < 4096);
        // 复用的分级帧仍要能升级到原图。
        QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    }
    QTRY_COMPARE(item()->pixmap().size(), QSize(4096, 2048));
    QCOMPARE(item()->pixmap().toImage(), load_image_file(paths[0]).first);
    settle();

    QCOMPARE(write_image("revisit-b.jpg", {160, 90}), paths[1]);
    viewer.open_from_list(paths, 1);
    QTRY_VERIFY(viewer.windowTitle().contains("160x90"));

    // 原始大小模式不能拿分级帧充当原图。
    for (auto* action : viewer.findChildren<QAction*>())
    {
        if (action->isCheckable() && action->data().isValid() &&
            action->data().toInt() == static_cast<int>(image_viewer_window::view_mode::actual_size) &&
            action->actionGroup() && action->actionGroup()->actions().size() == 3)
        {
            action->trigger();
        }
    }
    {
        const pool_blocker pending;
        viewer.open_from_list(paths, 2);
        QVERIFY(!is_displaying(viewer, paths[2]));
    }
    QTRY_VERIFY(is_displaying(viewer, paths[2]));
    QCOMPARE(item()->pixmap().size(), QSize(4096, 2048));
}

void viewer_test::double_click_toggles_actual_size()
{
    const QString path = write_image("large.png", QSize(3000, 2000));
    image_viewer_window viewer;
    viewer.resize(800, 600);
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    auto* view = viewer.findChild<QGraphicsView*>();
    const qreal fitted = view->transform().m11();
    QVERIFY(fitted < 0.5);
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QCOMPARE(view->transform().m11(), 1.0);
    QTest::mouseDClick(view->viewport(), Qt::LeftButton);
    QCOMPARE(view->transform().m11(), fitted);
}

void viewer_test::generated_file_sizes()
{
    QRandomGenerator random(371);
    for (int i = 0; i < 10000; ++i)
    {
        const qint64 bytes = i % 2 ? random.generate64() >> 1 : random.bounded(2 * 1024 * 1024);
        const auto text = file_size_text(bytes);
        if (bytes < 1024)
        {
            QCOMPARE(text, QString::number(bytes) + " B");
            continue;
        }
        const bool mb = bytes >= 1048576;
        const int unit = mb ? 1048576 : 1024;
        const int scale = mb ? 100 : 10;
        auto number = text.section(' ', 0, 0);
        QCOMPARE(text.section(' ', 1), mb ? QString("MB") : QString("KB"));
        QCOMPARE(number.section('.', 1).size(), mb ? 2 : 1);
        const auto delta = number.remove('.').toLongLong() - (bytes / unit) * scale;
        const auto error = delta * unit - (bytes % unit) * scale;
        QVERIFY2(-unit < 2 * error && 2 * error <= unit, qPrintable(QString::number(bytes) + " -> " + text));
    }
}

void viewer_test::wheel_motion_is_local_to_the_image()
{
    const QStringList paths{write_image("a.png"), write_image("b.png"), write_image("c.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.open_from_list(paths, 0);
    auto* view = viewer.findChild<QGraphicsView*>();
    const auto turn = [view](int angle, int pixels)
    {
        QWheelEvent event({}, {}, QPoint(0, pixels), QPoint(0, angle), Qt::NoButton, Qt::NoModifier, Qt::NoScrollPhase, false);
        QApplication::sendEvent(view->viewport(), &event);
    };
    QRandomGenerator random(371);
    for (int i = 0; i < 16; ++i)
    {
        const int index = i % 2;
        if (i) { QTest::keyClick(&viewer, index ? Qt::Key_Right : Qt::Key_Left); }
        QTRY_VERIFY(is_displaying(viewer, paths.at(index)));
        if (i < 2) { turn(-60, 0); }
        else if (index) { turn(random.bounded(-119, 120), 0); }
        else { turn(0, random.bounded(-59, 60)); }
        QCOMPARE(viewer.current_image_index(), index);
    }
    turn(0, std::numeric_limits<int>::min());
    QCOMPARE(viewer.current_image_index(), 2);
}

void viewer_test::wheel_turns_page_when_image_fits()
{
    const QStringList paths = {write_image("small.png"), write_image("tall.png", QSize(400, 4000)), write_image("last.png")};
    image_viewer_window viewer;
    viewer.resize(800, 600);
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    QTRY_VERIFY(is_displaying(viewer, paths[0]));
    auto* view = viewer.findChild<QGraphicsView*>();
    const auto scroll = [view](int delta)
    {
        const QPointF center = view->viewport()->rect().center();
        QWheelEvent wheel(center, view->viewport()->mapToGlobal(center), QPoint(), QPoint(0, delta), Qt::NoButton,
                          Qt::NoModifier, Qt::NoScrollPhase, false);
        QApplication::sendEvent(view->viewport(), &wheel);
    };
    // 不足一格的位移累加后才翻图。
    scroll(-60);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    scroll(-60);
    QCOMPARE(viewer.current_image_path(), paths[1]);
    scroll(-120);
    QCOMPARE(viewer.current_image_path(), paths[1]);
    scroll(120);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    scroll(-120);
    QTRY_VERIFY(is_displaying(viewer, paths[1]));
    // 图片超出窗口时滚轮只滚动画面。
    find_action(viewer, "1:1")->trigger();
    QTest::qWait(200);
    const int before = view->verticalScrollBar()->value();
    scroll(-120);
    QCOMPARE(viewer.current_image_path(), paths[1]);
    QVERIFY(view->verticalScrollBar()->value() > before);
    find_action(viewer, "适应窗口")->trigger();
}

void viewer_test::context_menu_acts_on_current_image()
{
    const QString path = write_image("menu.png");
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    QSignalSpy trashed(&viewer, &image_viewer_window::request_move_to_trash);
    QSignalSpy revealed(&viewer, &image_viewer_window::request_reveal_path);
    QTimer::singleShot(0, &viewer, [&]()
    {
        auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
        if (menu == nullptr)
        {
            return;
        }
        for (auto* action : menu->actions())
        {
            if (QStringList{"复制路径", "定位文件", "移到回收站"}.contains(action->text()))
            {
                action->trigger();
            }
        }
        menu->close();
    });
    auto* viewport = viewer.findChild<QGraphicsView*>()->viewport();
    QContextMenuEvent event(QContextMenuEvent::Mouse, QPoint(50, 50), viewport->mapToGlobal(QPoint(50, 50)));
    QApplication::sendEvent(viewport, &event);
    QCOMPARE(QGuiApplication::clipboard()->text(), path);
    QCOMPARE(revealed.size(), 1);
    QCOMPARE(trashed.size(), 1);
    QCOMPARE(trashed.first().first().toString(), path);
}

void viewer_test::boundary_navigation_is_reported()
{
    const QStringList paths = {write_image("a.png"), write_image("b.png")};
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[0]);
    auto* view = viewer.findChild<QGraphicsView*>();
    QTest::keyClick(view, Qt::Key_Left);
    QCOMPARE(viewer.statusBar()->currentMessage(), QString("已经是第一张"));
    QTest::keyClick(view, Qt::Key_Right);
    QCOMPARE(viewer.statusBar()->currentMessage(), QString());
    QTest::keyClick(view, Qt::Key_Right);
    QCOMPARE(viewer.statusBar()->currentMessage(), QString("已经是最后一张"));
}

void viewer_test::full_screen_hides_bars()
{
    const QString path = write_image("portrait.png", QSize(1000, 4000));
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    const auto* view = viewer.findChild<QGraphicsView*>();
    const auto* viewport = view->viewport();
    const auto fits = [&]()
    {
        const qreal shown = 4000 * view->transform().m11();
        return shown <= viewport->height() && shown > viewport->height() - 10;
    };
    const auto* toolbar = viewer.findChild<QToolBar*>("preview_toolbar");
    QVERIFY(toolbar->isVisible());
    const auto move_pointer = [&](const QPoint& position)
    {
        QMouseEvent move(QEvent::MouseMove, position, viewport->mapToGlobal(position), Qt::NoButton, Qt::NoButton, Qt::NoModifier);
        QApplication::sendEvent(const_cast<QWidget*>(viewport), &move);
    };
    viewer.showFullScreen();
    QTRY_VERIFY(viewer.isFullScreen());
    QVERIFY(!toolbar->isVisible() && !viewer.statusBar()->isVisible());
    move_pointer(QPoint(200, 300));
    QVERIFY(!toolbar->isVisible());
    QTRY_VERIFY(fits());
    move_pointer(QPoint(200, 0));
    QTRY_VERIFY(toolbar->isVisible());
    QVERIFY(fits());
    move_pointer(QPoint(200, 301));
    QVERIFY(!toolbar->isVisible());
    QVERIFY(fits());
    QTRY_COMPARE_WITH_TIMEOUT(viewport->cursor().shape(), Qt::BlankCursor, 4000);
    move_pointer(QPoint(210, 300));
    QVERIFY(viewport->cursor().shape() != Qt::BlankCursor);
    viewer.showNormal();
    QTRY_VERIFY(!viewer.isFullScreen());
    QVERIFY(toolbar->isVisible() && viewer.statusBar()->isVisible());
}

void viewer_test::zoom_stays_in_range()
{
    const QString path = write_image("zoom.png");
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    const auto* view = viewer.findChild<QGraphicsView*>();
    const auto scale_after = [&](const QString& action, int steps)
    {
        for (int i = 0; i < steps; ++i)
        {
            find_action(viewer, action)->trigger();
        }
        return view->transform().m11();
    };
    const qreal largest = scale_after("放大", 100);
    QVERIFY2(largest >= 8 && largest <= 100, qPrintable(QString::number(largest)));
    const qreal smallest = scale_after("缩小", 200);
    QVERIFY2(smallest >= 0.01 && smallest <= 0.1, qPrintable(QString::number(smallest)));
    // 到达边界后仍能往回缩放。
    QVERIFY(scale_after("放大", 1) > smallest);
}

void viewer_test::preview_limits()
{
    constexpr int limit = 16 * 1024 * 1024;
    const QByteArray svg = R"(<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"/>)";
    QByteArray document = svg.leftJustified(limit, ' ');
    const auto path = write_file("boundary.unknown", document);
    QCOMPARE(load_image_file(path).first.size(), QSize(4, 2));
    document.append(' ');
    const QString oversized = "图片过大，无法安全解码";
    QCOMPARE(load_image_file(write_file("large.svg", document)).second, oversized);
    QCOMPARE(load_image_file(write_file("large.unknown", document)).second, oversized);
    z_stream stream{};
    QCOMPARE(deflateInit2(&stream, 1, Z_DEFLATED, MAX_WBITS + 16, 8, Z_DEFAULT_STRATEGY), Z_OK);
    QByteArray gzip(deflateBound(&stream, document.size()), Qt::Uninitialized);
    stream.next_in = reinterpret_cast<Bytef*>(document.data());
    stream.avail_in = document.size();
    stream.next_out = reinterpret_cast<Bytef*>(gzip.data());
    stream.avail_out = gzip.size();
    const int result = deflate(&stream, Z_FINISH);
    gzip.resize(stream.total_out);
    deflateEnd(&stream);
    QCOMPARE(result, Z_STREAM_END);
    QCOMPARE(load_image_file(write_file("large.svgz", gzip)).second, oversized);

    const auto huge = QByteArray(R"(<svg xmlns="http://www.w3.org/2000/svg" width="8193" height="8192"/>)");
    QCOMPARE(load_image_file(write_file("huge.svg", huge)).second, oversized);
    auto gif = animated_gif();
    gif.replace(6, 4, QByteArray::fromHex("ffffffff"));
    const auto large_gif = write_file("huge.gif", gif);
    preview_result oversized_movie(large_gif);
    oversized_movie.mode = preview_result::playback::detect;
    oversized_movie.decode({}, 0, {});
    QVERIFY(oversized_movie.mode != preview_result::playback::animated);
    QCOMPARE(oversized_movie.error, oversized);
    QCOMPARE(load_image_file(large_gif).second, oversized);

    const auto jpg = write_image("single.jpg");
    const auto can_decode_large = [](const QString& path)
    {
        QImageReader reader(path);
        return fits_decode_budget(reader, {18432, 16384});
    };
    QVERIFY(can_decode_large(jpg));
    QFile source(jpg);
    QVERIFY(source.open(QIODevice::ReadOnly));
    auto jpeg = source.readAll();
    jpeg.replace("\xff\xc0", "\xff\xc2");
    QVERIFY(!can_decode_large(write_file("progressive.jpg", jpeg)));
    jpeg.replace("\xff\xc2", "\xff\xc0");
    const auto scan = jpeg.indexOf("\xff\xda");
    QVERIFY(scan > 0);
    jpeg[scan + 4] = 1;
    QVERIFY(!can_decode_large(write_file("split.jpg", jpeg)));
}

void viewer_test::pam_samples()
{
    const QByteArray header = "P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
    const auto rgba = load_image_file(write_file("rgba.pam", header + QByteArray::fromHex("11223344")));
    QCOMPARE(rgba.first.pixel(0, 0), qRgba(17, 34, 51, 68));
    const QByteArray gray = "P7\n# 16 bits\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 65535\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n";
    const auto alpha = load_image_file(write_file("gray.pnm", gray + QByteArray::fromHex("aaaa5555")));
    QCOMPARE(alpha.first.pixel(0, 0), qRgba(170, 170, 170, 85));
    QVERIFY(load_image_file(write_file("partial.pam", header + "abc")).first.isNull());
    auto invalid = header;
    QVERIFY(load_image_file(write_file("invalid.pam", invalid.replace("DEPTH 4", "DEPTH 9") + "abcd")).first.isNull());
    auto large = header;
    QCOMPARE(load_image_file(write_file("large.pam", large.replace("WIDTH 1", "WIDTH 2147483647"))).second, QString("图片过大，无法安全解码"));
}

void viewer_test::status_shows_png_text()
{
    const QString path = dir_.filePath("text.png");
    QImage image(40, 20, QImage::Format_RGB32);
    image.fill(Qt::blue);
    image.setText("DateTimeOriginal", "0000:00:00 00:00:00");
    image.setText("DateTimeDigitized", "    :  :     :  :  ");
    image.setText("DateTime", "2024:01:02 03:04:05");
    image.setText("Make", "Abc");
    image.setText("Model", "X10");
    QVERIFY(image.save(path));
    image_viewer_window viewer;
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    const auto* label = viewer.findChild<QLabel*>("status_image_info");
    QCOMPARE(label->text(), QString("text.png | PNG | 40x20 | %1 | 2024:01:02 03:04:05 | Abc X10").arg(file_size_text(QFileInfo(path).size())));
    // 文件名可含 HTML 标记，状态栏必须原样显示。
    QCOMPARE(label->textFormat(), Qt::PlainText);
}

void viewer_test::status_shows_jpeg_exif()
{
    const QByteArray tiff = QByteArray::fromHex(
                                "49492a0008000000"
                                "0300"
                                "0f01020004000000" "41626300"
                                "1001020004000000" "58313000"
                                "3201020014000000" "32000000"
                                "00000000") +
                            QByteArray("2024:01:02 03:04:05\0", 20);
    const QByteArray payload = QByteArray("Exif\0\0", 6) + tiff;
    QByteArray segment = QByteArray::fromHex("ffe1");
    segment.append('\0').append(static_cast<char>(payload.size() + 2)).append(payload);
    QFile plain(write_image("plain.jpg"));
    QVERIFY(plain.open(QIODevice::ReadOnly));
    const QString path = write_file("exif.jpg", plain.readAll().insert(2, segment));
    image_viewer_window viewer;
    viewer.set_image_path(path);
    QTRY_VERIFY(is_displaying(viewer, path));
    const QString info = viewer.findChild<QLabel*>("status_image_info")->text();
    QVERIFY2(info.endsWith(" | 2024:01:02 03:04:05 | Abc X10"), qPrintable(info));
}

void viewer_test::shortcut_table_is_complete()
{
    image_viewer_window viewer;
    viewer.show();
    QVERIFY(QTest::qWaitForWindowActive(&viewer));
    QStringList actual;
    QTimer::singleShot(0, &viewer, [&]()
    {
        auto* dialog = qobject_cast<QDialog*>(QApplication::activeModalWidget());
        if (dialog == nullptr)
        {
            return;
        }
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
    QTest::keyClick(&viewer, Qt::Key_Question);
    QCOMPARE(actual.first(), QString("预览"));
    QVERIFY(!actual.contains("图库"));
    QVERIFY(actual.contains("适应窗口=Ctrl+0"));
    QVERIFY(actual.contains("原始大小=Ctrl+1"));
    QVERIFY(actual.contains("适应宽度=Ctrl+2"));
    QVERIFY(actual.contains("显示快捷键=?"));
    QVERIFY(actual.contains("鼠标操作"));
}

int main(int argc, char** argv) { return run_isolated_test<viewer_test>(argc, argv); }

#include "viewer_test.moc"
