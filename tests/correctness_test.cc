#include <array>
#include <future>
#include "image_pipeline.h"
#include <QApplication>
#include <QBuffer>
#include <QColorSpace>
#include <QDataStream>
#include <QGraphicsView>
#include <QGraphicsPixmapItem>
#include <QMovie>
#include <QPointer>
#include <QImageReader>
#include <QImageWriter>
#include <QFile>
#include <QFileInfo>
#include <QDateTime>
#include <QCryptographicHash>
#include <QDropEvent>
#include <QMimeData>
#include <QDir>
#include <QLocale>
#include <QStandardPaths>
#include <QSignalSpy>
#include <QRandomGenerator>
#include <QTemporaryDir>
#include <QThread>
#include <QtTest>
#include "pool_blocker.h"
#include <algorithm>
#include "app_theme.h"
#include "common_types.h"
#include "file_scanner.h"
#include "image_loader.h"
#include "image_viewer_window.h"
#include "main_window.h"
#include "waterfall_item.h"
#include "waterfall_scene.h"
#include "waterfall_view.h"
#include <QAction>
#include <QScrollBar>
#include <QScopeGuard>
#include <QWheelEvent>
#include <QScreen>
#include <QMessageBox>
#include <QAbstractButton>
#include <QLineEdit>
#include <QToolButton>
#include <QMenu>
#include <QToolTip>
#include <QToolBar>
#include <QHeaderView>
#include <QTableWidget>
#include <QDialog>
#include <QGraphicsSceneContextMenuEvent>
#include <QStatusBar>
#include <QSettings>
#include <QLibrary>
#include <QCursor>
#include <csignal>
#include <memory>
#include <zlib.h>
#ifdef Q_OS_UNIX
#include <sys/resource.h>
#endif

namespace
{
constexpr char kAnimatedGif[] =
    "R0lGODlhAgACAIEAAP8AAAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAAAgACAAAIBgABCAQQEAAh+QQBCgABACwAAAAAAgACAIEAAP8AAAAAAAAAAAAIBgABCAQQEAA7";

bool drop_folder(main_window& window, const QString& path)
{
    QMimeData mime;
    mime.setUrls({QUrl::fromLocalFile(path)});
    QDragEnterEvent enter(QPoint(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &enter);
    QDropEvent drop(QPointF(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &drop);
    return enter.isAccepted() && drop.isAccepted();
}
}

class scaled_view : public waterfall_view
{
   public:
    qreal ratio = 1;

   protected:
    int metric(PaintDeviceMetric metric) const override
    {
        if (metric == PdmDevicePixelRatio) { return qRound(ratio); }
        if (metric == PdmDevicePixelRatioScaled) { return qRound(ratio * devicePixelRatioFScale()); }
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
        if (metric == PdmDevicePixelRatioF_EncodedA || metric == PdmDevicePixelRatioF_EncodedB)
        {
            return encodeMetricF(metric, ratio);
        }
#endif
        return waterfall_view::metric(metric);
    }
};

class loader_worker
{
   public:
    loader_worker()
    {
        loader = new image_loader();
        loader->moveToThread(&thread);
        QObject::connect(&thread, &QThread::finished, loader, &QObject::deleteLater);
    }

    ~loader_worker() { finish(); }

    // 销毁加载器，并等待已提交的磁盘缓存写完。
    void finish()
    {
        if (loader == nullptr) { return; }
        loader->stop();
        if (!thread.isRunning())
        {
            thread.start();
        }
        thread.quit();
        thread.wait();
        loader = nullptr;
    }

    QThread thread;
    image_loader* loader;
};

class correctness_test : public QObject
{
    Q_OBJECT

   private slots:
    void large_visible_batch();
    void queued_cache_clear();
    void relayout_preserves_image_data();
    void relayout_preserves_image();
    void relayout_keeps_anchor();
    void dpr_refresh_keeps_image();
    void dpr_reuses_existing_pixels();
    void item_reuse_resets_image();
    void latest_layout_width_data();
    void latest_layout_width();
    void no_background_preload();
    void stale_queued_scans();
    void exif_orientation_data();
    void exif_orientation();
    void thumbnail_file_replaced();
    void viewer_file_replaced_data();
    void viewer_file_replaced();
    void movie_stops_on_close();
    void tall_image_stays_visible();
    void item_geometry_data();
    void item_geometry();
    void main_window_switches_folders();
    void fast_navigation();
    void large_image_and_close();
    void loader_cancel_and_clear();
    void thumbnail_batch_changes_during_load_data();
    void thumbnail_batch_changes_during_load();
    void oversized_decode_does_not_block();
    void bounded_queue_bypass();
    void cancelled_decode_is_reused();
    void decode_budget_is_bounded();
    void decode_budget_tracks_available_memory();
    void cancelled_batch_does_not_publish_partial_images();
    void reordering_wakes_blocked_queue_data();
    void reordering_wakes_blocked_queue();
    void clear_cache_during_decode_data();
    void clear_cache_during_decode();
    void stop_discards_unfinished_decode();
    void scanner_cancel_during_batch();
#ifdef IMAGEVIEWER_JPEG_BANDS
    void jpeg_band_pixels_data();
    void jpeg_band_pixels();
    void jpeg_band_retry();
    void jpeg_cached_ranges();
    void scrolling_retains_adjacent_rows();
#endif
    void preview_does_not_complete_request();
    void jump_replaces_pending_band();
    void large_sequential_band();
    void gallery_bands_data();
    void gallery_bands();
    void panorama_is_requested_data();
    void panorama_is_requested();
    void loader_failure_finishes();
    void thumbnail_source_counts();
    void thumbnail_size_reuse();
    void foreground_is_serial();
    void navigation_focus_data();
    void navigation_focus();
    void catalog_snapshot_is_shared();
    void thumbnail_budget_and_bound();
    void visible_requests_first();
    void disk_cache_budget();
    void disk_cache_store_evicts_oldest_data();
    void disk_cache_store_evicts_oldest();
    void disk_cache_pending_budget();
    void saturated_writer_keeps_delivering();
    void shared_pixel_read_data();
    void shared_pixel_read();
    void disk_cache_clear_drops_pending();
    void clear_cache_after_decode();
    void shared_thumbnail_cache();
    void failed_cache_write_preserves_files_data();
    void failed_cache_write_preserves_files();
    void thumbnail_alpha_roundtrip();
    void png16_thumbnail_roundtrip_data();
    void png16_thumbnail_roundtrip();
    void png16_streamed_thumbnail_matches_qt_data();
    void png16_streamed_thumbnail_matches_qt();
    void thumbnail_alpha_downscale_data();
    void thumbnail_alpha_downscale();
    void main_close_closes_viewer();
    void scanner_reports_root_error();
    void theme_keeps_scene_items();
    void status_bar_is_compact_and_centered();
    void theme_styles_menus_and_scrollbars();
    void scroll_updates_during_motion();
    void viewer_error_is_visible_data()
    {
        QTest::addColumn<int>("zoom");
        for (int steps : {-20, -1, 0, 1, 10, 20}) { QTest::newRow(qPrintable(QString::number(steps))) << steps; }
    }
    void viewer_error_is_visible();
    void scanner_sort_modes_data();
    void scanner_reverse_order();
    void scanner_sort_modes();
    void clear_resets_scroll_range();
    void reprioritize_after_scroll();
    void same_path_replaced_inflight();
    void layout_result_is_consumed();
    void natural_sort_in_c_locale();
    void viewer_snapshot_is_shared();
    void scanner_formats_data();
    void scanner_formats();
    void jpeg_cache_roundtrip();
    void only_visible_requests();
    void scrolled_result_skips_old();
    void viewer_status_tracks_loading();
    void desktop_interactions();
    void trash_fresh_data_home();
    void thumbnail_native_size_data();
    void thumbnail_native_size();
    void item_uses_smooth_transform();
    void viewer_keeps_window_geometry();
    void viewer_rotation_shortcut();
    void open_selected_with_keyboard_data();
    void open_selected_with_keyboard();
    void viewer_mouse_navigation();
    void viewer_wheel_zoom_data();
    void viewer_wheel_zoom();
    void context_sort_controls();
    void compact_preview_controls();
    void custom_header_data();
    void custom_header();
    void header_follows_theme();
    void classic_themes_follow_both_windows();
    void night_mode_restores_light_theme();
    void keyboard_context_menu_data();
    void keyboard_context_menu();
    void directory_context();
    void gallery_toolbar_actions();
    void preview_toolbar_actions();
    void shortcuts_open_table_data();
    void shortcuts_open_table();
    void card_focus_state();
    void scene_focus_tracks_path();
    void recent_menu_is_flat();
    void sorting_is_in_context_menu();
    void xcb_header_gestures();
};

void correctness_test::large_visible_batch()
{
    QTemporaryDir dir;
    QVERIFY(dir.isValid());
    QImage image(200, 2, QImage::Format_RGB32);
    image.fill(Qt::red);

    QList<image_meta> models;
    for (int i = 0; i < 240; ++i)
    {
        const QString path = dir.filePath(QString::number(i) + ".png");
        QVERIFY(image.save(path));
        models.append({path, image.size()});
    }

    loader_worker worker;
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(440, 2000);
    view.show();
    QTRY_VERIFY(view.viewport()->height() > 1900);
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    connect(worker.loader, &image_loader::thumbnail_loaded, &scene, &waterfall_scene::on_image_loaded);

    int submissions = 0;
    connect(&scene, &waterfall_scene::request_load_batch, &scene, [&](const QList<load_task>& tasks)
    {
        ++submissions;
        worker.loader->request_thumbnails(tasks);
    });
    scene.add_images(models);
    scene.layout_models(440);
    QTRY_VERIFY(submissions > 0);
    scene.update_viewport(QRectF(0, 0, 440, 2000));
    QCOMPARE(submissions, 1);

    worker.thread.start();
    QTRY_COMPARE(loaded.size(), models.size());
}

void correctness_test::queued_cache_clear()
{
    loader_worker worker;
    const QString marker = worker.loader->disk_cache_dir_ + "/" + QString(64, 'a') + ".thumb";
    QFile file(marker);
    QVERIFY(file.open(QIODevice::WriteOnly));
    file.close();

    worker.thread.start();
    QVERIFY(QMetaObject::invokeMethod(worker.loader, &image_loader::clear_cache, Qt::QueuedConnection));
    QTRY_VERIFY_WITH_TIMEOUT(!QFileInfo::exists(marker), 500);
}

void correctness_test::relayout_preserves_image_data()
{
    QTest::addColumn<bool>("append_batch");
    QTest::newRow("resize") << false;
    QTest::newRow("append-during-resize") << true;
}

void correctness_test::relayout_preserves_image()
{
    QFETCH(bool, append_batch);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"first.png", QSize(100, 50)}});
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    scene.update_viewport(QRectF(0, 0, 440, 600));
    QVERIFY(!requests.isEmpty());
    const auto task = qvariant_cast<QList<load_task>>(requests.first().first()).first();
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    scene.on_image_loaded(task.id, task.path, image, task.session_id);

    waterfall_item* item = nullptr;
    for (auto* candidate : scene.items())
    {
        auto* thumbnail = dynamic_cast<waterfall_item*>(candidate);
        if (thumbnail != nullptr && thumbnail->isVisible() && thumbnail->get_index() == 0)
        {
            item = thumbnail;
            break;
        }
    }
    QVERIFY(item != nullptr);
    pool_blocker blocker;
    scene.layout_models(640);
    if (append_batch)
    {
        scene.add_images({{"second.png", QSize(100, 50)}});
    }
    blocker.unblock();
    QTRY_COMPARE(scene.sceneRect().width(), 640);
    QCOMPARE(item->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
    QCOMPARE(item->mapRectToScene(QRectF(item->pixmap().rect())).width(), 305);
}

void correctness_test::relayout_keeps_anchor()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    connect(&view, &waterfall_view::view_resized, &scene, &waterfall_scene::layout_models);
    view.resize(800, 600);
    view.show();
    QList<image_meta> images;
    for (int index = 0; index < 2000; ++index)
    {
        images.append({QString::number(index) + ".jpg", QSize(400, 200 + index % 7 * 100)});
    }
    scene.add_images(images);
    scene.layout_models(view.viewport()->width());
    QTRY_COMPARE(scene.last_layout_index_, size_t(2000));
    QTest::qWait(200);
    QVERIFY(scene.focus_path("1000.jpg"));
    scene.clearSelection();
    QTest::qWait(40);
    for (int width : {1150, 620, 800})
    {
        const QRectF visible = view.mapToScene(view.viewport()->rect()).boundingRect();
        int anchor = -1;
        qreal distance = std::numeric_limits<qreal>::max();
        for (auto it = scene.active_items_.cbegin(); it != scene.active_items_.cend(); ++it)
        {
            const QRectF rect = scene.all_models_[it.key()].layout_rect;
            const qreal candidate = std::abs(rect.center().y() - visible.center().y()) * 10000 +
                                    std::abs(rect.center().x() - visible.center().x());
            if (rect.intersects(visible) && candidate < distance)
            {
                anchor = it.key();
                distance = candidate;
            }
        }
        QVERIFY(anchor >= 0);
        const QRectF old_rect = scene.all_models_[anchor].layout_rect;
        const qreal fraction = std::clamp((visible.center().y() - old_rect.top()) / old_rect.height(), 0.0, 1.0);
        const qreal relative = (old_rect.top() + fraction * old_rect.height() - visible.top()) / visible.height();
        view.resize(width, 600);
        QTest::qWait(220);
        QTRY_VERIFY(!scene.is_laying_out_);
        const QRectF after = view.mapToScene(view.viewport()->rect()).boundingRect();
        const QRectF rect = scene.all_models_[anchor].layout_rect;
        const qreal actual = (rect.top() + fraction * rect.height() - after.top()) / after.height();
        QVERIFY2(std::abs(actual - relative) < 0.02, qPrintable(QString("image=%1 relative=%2 actual=%3 width=%4").arg(anchor).arg(relative).arg(actual).arg(width)));
    }
}

void correctness_test::dpr_refresh_keeps_image()
{
    waterfall_scene scene;
    scaled_view view;
    view.setScene(&scene);
    view.resize(500, 400);
    view.show();
    QSignalSpy requested(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"photo.jpg", QSize(4000, 3000)}});
    scene.layout_models(view.viewport()->width());
    QTRY_COMPARE(requested.size(), 1);
    auto task = qvariant_cast<QList<load_task>>(requested.last()[0]).first();
    QImage image(task.target_size, QImage::Format_RGB32);
    image.fill(Qt::green);
    scene.on_image_loaded(task.id, task.path, image, task.session_id);
    auto* item = scene.active_items_[0];
    const qint64 old_key = item->pixmap().cacheKey();
    for (qreal ratio : {1.5, 2.0})
    {
        const int previous = requested.size();
        view.ratio = ratio;
        QCOMPARE(view.devicePixelRatioF(), ratio);
        QEvent event(QEvent::ScreenChangeInternal);
        QApplication::sendEvent(&view, &event);
        QTRY_COMPARE(requested.size(), previous + 1);
        task = qvariant_cast<QList<load_task>>(requested.last()[0]).first();
        QCOMPARE(task.target_size.width(), qRound(scene.all_models_[0].layout_rect.width() * ratio));
        QVERIFY(!item->pixmap().isNull());
        if (ratio == 1.5) { QCOMPARE(item->pixmap().cacheKey(), old_key); }
        const qint64 retained_key = item->pixmap().cacheKey();
        QImage next;
        if (ratio == 1.5)
        {
            next = QImage(task.target_size, QImage::Format_RGB32);
            next.fill(Qt::green);
        }
        scene.on_image_loaded(task.id, task.path, next, task.session_id);
        if (ratio == 2)
        {
            QCOMPARE(item->pixmap().cacheKey(), retained_key);
            QCOMPARE(item->state(), waterfall_item::load_state::ready);
        }
    }
    const int previous = requested.size();
    view.ratio = 1;
    QEvent event(QEvent::ScreenChangeInternal);
    QApplication::sendEvent(&view, &event);
    QTest::qWait(50);
    QCOMPARE(requested.size(), previous);
    QCOMPARE(item->state(), waterfall_item::load_state::ready);
}

void correctness_test::dpr_reuses_existing_pixels()
{
    waterfall_scene scene;
    scaled_view view;
    view.setScene(&scene);
    view.resize(400, 400);
    view.show();
    scene.add_images({{"photo.jpg", QSize(4000, 3000)}});
    QSignalSpy requested(&scene, &waterfall_scene::request_load_batch);
    scene.layout_models(view.viewport()->width());
    QTRY_COMPARE(requested.size(), 1);
    auto task = qvariant_cast<QList<load_task>>(requested.last()[0]).first();
    QImage image(task.target_size, QImage::Format_RGB32);
    image.fill(Qt::blue);
    scene.on_image_loaded(task.id, task.path, image, task.session_id);
    const qint64 key = scene.active_items_[0]->pixmap().cacheKey();
    view.resize(260, 400);
    scene.layout_models(view.viewport()->width());
    QTRY_COMPARE(qRound(scene.sceneRect().width()), view.viewport()->width());
    view.ratio = 1.5;
    QEvent changed(QEvent::ScreenChangeInternal);
    QApplication::sendEvent(&view, &changed);
    QTest::qWait(40);
    QVERIFY(image.width() >= qRound(scene.all_models_[0].layout_rect.width() * view.ratio));
    QCOMPARE(requested.size(), 1);
    QCOMPARE(scene.active_items_[0]->pixmap().cacheKey(), key);
    view.ratio = 2;
    QApplication::sendEvent(&view, &changed);
    QTRY_COMPARE(requested.size(), 2);
    task = qvariant_cast<QList<load_task>>(requested.last()[0]).first();
    QCOMPARE(task.target_size.width(), qRound(scene.all_models_[0].layout_rect.width() * view.ratio));
}

void correctness_test::item_reuse_resets_image()
{
    waterfall_item item;
    layout_model model{QSize(100, 50), QRectF(10, 10, 200, 100)};
    item.bind_model(model, 0, "first.png", 200, 1);
    QPixmap image(100, 50);
    image.fill(Qt::red);
    item.set_pixmap_safe(image);
    item.reset();
    item.bind_model(model, 0, "second.png", 200, 2);
    QCOMPARE(item.pixmap().toImage().pixelColor(0, 0), QColor(Qt::lightGray));
}

void correctness_test::latest_layout_width_data()
{
    QTest::addColumn<QString>("sequence");
    QTest::newRow("repeat-then-new-width") << QString("repeat");
    QTest::newRow("return-to-applied-width") << QString("return");
    QTest::newRow("finished-before-notification") << QString("notification");
    QTest::newRow("clear-during-layout") << QString("clear");
}

void correctness_test::latest_layout_width()
{
    QFETCH(QString, sequence);
    waterfall_scene scene;
    scene.add_images({{"first.png", QSize(100, 50)}});
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);

    pool_blocker blocker;
    scene.layout_models(640);
    if (sequence == "return")
    {
        scene.layout_models(440);
    }
    else if (sequence == "clear")
    {
        scene.clear_items();
        scene.add_images({{"second.png", QSize(50, 100)}});
        scene.layout_models(840);
    }
    else if (sequence == "repeat")
    {
        scene.layout_models(640);
    }
    blocker.unblock();
    QVERIFY(QThreadPool::globalInstance()->waitForDone(5000));
    if (sequence == "notification")
    {
        scene.layout_models(840);
    }
    QCoreApplication::sendPostedEvents();
    QCoreApplication::processEvents();

    if (sequence == "return")
    {
        QCOMPARE(scene.sceneRect().width(), 440);
        return;
    }
    if (sequence == "repeat")
    {
        QTRY_COMPARE(scene.sceneRect().width(), 640);
        scene.layout_models(840);
    }
    QTRY_COMPARE_WITH_TIMEOUT(scene.sceneRect().width(), 840, 500);
}

void correctness_test::no_background_preload()
{
    QTemporaryDir dir;
    QStringList paths;
    for (int i = 0; i < 3; ++i)
    {
        QImage image(100, 50, QImage::Format_RGB32);
        image.fill(Qt::blue);
        paths.append(dir.filePath(QString::number(i) + ".png"));
        QVERIFY(image.save(paths.back()));
    }
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[1]);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    QCOMPARE(viewer.findChildren<QFutureWatcherBase*>().size(), 1);
    viewer.show();
    QVERIFY(viewer.close());
    viewer.show();
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[2]);
    QTRY_VERIFY(viewer.windowTitle().contains("2.png (100x50)"));
    QCOMPARE(viewer.findChildren<QFutureWatcherBase*>().size(), 1);
}

void correctness_test::stale_queued_scans()
{
    QTemporaryDir dir;
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(dir.filePath("image.png")));

    file_scanner scanner;
    QSignalSpy finished(&scanner, &file_scanner::scan_finished);
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    for (int pending : {1, 2, 3, 8, 31})
    {
        for (bool cancel : {false, true})
        {
            int latest = 0;
            for (int i = 0; i < pending; ++i)
            {
                latest = scanner.stop_scan();
                QMetaObject::invokeMethod(&scanner, [&, latest]()
                {
                    scanner.start_scan(dir.path(), latest, 0, false);
                }, Qt::QueuedConnection);
            }
            if (cancel) { scanner.stop_scan(); }
            QCoreApplication::sendPostedEvents(&scanner, QEvent::MetaCall);
            QCOMPARE(finished.size(), cancel ? 0 : 1);
            QCOMPARE(batches.size(), cancel ? 0 : 1);
            if (!cancel)
            {
                QCOMPARE(finished.takeFirst()[2].toInt(), latest);
                QCOMPARE(batches.takeFirst()[1].toInt(), latest);
            }
        }
    }
}

void correctness_test::exif_orientation_data()
{
    QTest::addColumn<QString>("sample");
    QTest::addColumn<int>("orientation");
    const QStringList samples = {"1.png", "2.webp", "3.png", "4.webp", "5prefix.webp", "6.png", "7.webp", "8anim.webp"};
    for (int i = 1; i <= 8; ++i)
    {
        QTest::newRow(qPrintable(QString("jpeg-%1").arg(i))) << QString() << i;
        QTest::newRow(qPrintable(samples[i - 1])) << samples[i - 1] << i;
    }
}

void correctness_test::exif_orientation()
{
    QFETCH(int, orientation);
    QTemporaryDir dir;
    QFETCH(QString, sample);
    const QString path = dir.filePath(sample.isEmpty() ? "oriented.jpg" : sample);
    if (!sample.isEmpty())
    {
        const QString fixture = "fixtures/orientation/" + sample;
        QVERIFY(QFile::copy(QFINDTESTDATA(qPrintable(fixture)), path));
    }
    else
    {
        QImage source(120, 60, QImage::Format_RGB32);
        for (int y = 0; y < source.height(); ++y)
        {
            for (int x = 0; x < source.width(); ++x)
            {
                const QColor color = y < 30 ? (x < 60 ? Qt::red : Qt::green) : (x < 60 ? Qt::blue : Qt::yellow);
                source.setPixelColor(x, y, color);
            }
        }
        QByteArray jpeg;
        QBuffer buffer(&jpeg);
        QVERIFY(buffer.open(QIODevice::WriteOnly));
        QVERIFY(source.save(&buffer, "JPEG", 100));
        QByteArray exif = QByteArray::fromHex("ffe1002245786966000049492a000800000001001201030001000000");
        exif.append(static_cast<char>(orientation));
        exif.append(QByteArray(7, '\0'));
        jpeg.insert(2, exif);
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        QCOMPARE(file.write(jpeg), jpeg.size());
        file.close();
    }
    const QSize display_size = orientation >= 5 ? QSize(60, 120) : QSize(120, 60);
    const QColor palette[] = {Qt::red, Qt::green, Qt::blue, Qt::yellow};
    const char* corners[] = {"0123", "1032", "3210", "2301", "0213", "2031", "3120", "1302"};

    file_scanner scanner;
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    scanner.start_scan(dir.path(), scanner.stop_scan(), 0, false);
    QCOMPARE(batches.size(), 1);
    const auto metadata = qvariant_cast<QList<image_meta>>(batches.first().first());
    QCOMPARE(metadata.first().original_size, display_size);

    for (int pass = 0; pass < 2; ++pass)
    {
        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        const QSize target_size = display_size * (2.0 / 3.0);
        worker.loader->request_thumbnails({{1, path, target_size, 1}});
        worker.thread.start();
        QTRY_COMPARE(loaded.size(), 1);
        const QImage thumbnail = qvariant_cast<QImage>(loaded.first()[2]);
        QCOMPARE(thumbnail.size(), target_size);
        for (const QPoint& corner : {QPoint(0, 0), QPoint(1, 0), QPoint(0, 1), QPoint(1, 1)})
        {
            const QColor actual = thumbnail.pixelColor(thumbnail.width() * (1 + 2 * corner.x()) / 4,
                                                       thumbnail.height() * (1 + 2 * corner.y()) / 4);
            const int index = corner.x() + 2 * corner.y();
            const QColor reference = palette[corners[orientation - 1][index] - '0'];
            QVERIFY(std::abs(actual.red() - reference.red()) < 10);
            QVERIFY(std::abs(actual.green() - reference.green()) < 10);
            QVERIFY(std::abs(actual.blue() - reference.blue()) < 10);
        }
    }
}

void correctness_test::thumbnail_file_replaced()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(path));
    const QDateTime modified = QFileInfo(path).lastModified();
    {
        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.thread.start();
        worker.loader->request_thumbnails({{1, path, QSize(50, 25), 1}});
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(qvariant_cast<QImage>(loaded.first()[2]).pixelColor(0, 0), QColor(Qt::red));

        image.fill(Qt::blue);
        QVERIFY(image.save(path));
        QFile file(path);
        QVERIFY(file.open(QIODevice::ReadWrite));
        QVERIFY(file.setFileTime(modified.addSecs(2), QFileDevice::FileModificationTime));
        file.close();
        worker.loader->request_thumbnails({{2, path, QSize(50, 25), 1}});
        QTRY_COMPARE(loaded.size(), 2);
        QCOMPARE(qvariant_cast<QImage>(loaded.last()[2]).pixelColor(0, 0), QColor(Qt::blue));
    }
    loader_worker worker;
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.thread.start();
    worker.loader->request_thumbnails({{3, path, QSize(50, 25), 1}});
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(qvariant_cast<QImage>(loaded.first()[2]).pixelColor(0, 0), QColor(Qt::blue));
}

void correctness_test::viewer_file_replaced_data()
{
    QTest::addColumn<bool>("reopen");
    QTest::newRow("same-window") << false;
    QTest::newRow("after-close") << true;
}

void correctness_test::viewer_file_replaced()
{
    QFETCH(bool, reopen);
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    const QString neighbor = dir.filePath("neighbor.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(path));
    image.fill(Qt::green);
    QVERIFY(image.save(neighbor));
    const QDateTime modified = QFileInfo(path).lastModified();
    image_viewer_window viewer;
    viewer.set_image_list({neighbor, path});
    viewer.set_image_path(path);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    if (reopen)
    {
        viewer.show();
        QVERIFY(viewer.close());
        viewer.show();
    }

    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(modified.addSecs(2), QFileDevice::FileModificationTime));
    file.close();
    viewer.set_image_path(path);
    auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    const auto shows_new_image = [scene]()
    {
        if (scene->items().size() != 1)
        {
            return false;
        }
        auto* item = dynamic_cast<QGraphicsPixmapItem*>(scene->items().first());
        return item != nullptr && item->pixmap().toImage().pixelColor(0, 0) == QColor(Qt::blue);
    };
    QTRY_VERIFY_WITH_TIMEOUT(shows_new_image(), 500);
}

void correctness_test::movie_stops_on_close()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("animated.gif");
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly));
    const QByteArray gif = QByteArray::fromBase64(kAnimatedGif);
    QCOMPARE(file.write(gif), gif.size());
    file.close();

    const QString still = dir.filePath("still.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::green);
    QVERIFY(image.save(still));

    // 从播放动图开始，枚举两次切换或关闭。静图解码延迟至最后一次操作之后完成。
    const QString actions[] = {path, still, QString()};
    for (const auto& first : actions)
    {
        for (const auto& last : actions)
        {
            QPointer<QFutureWatcherBase> watcher;
            QPointer<QMovie> movie;
            {
                image_viewer_window viewer;
                viewer.show();
                viewer.set_image_path(path);
                QTRY_VERIFY((movie = viewer.findChild<QMovie*>()));
                QCOMPARE(movie->frameCount(), 2);
                QCOMPARE(movie->cacheMode(), QMovie::CacheNone);
                QCOMPARE(movie->state(), QMovie::Running);
                pool_blocker pending;
                for (const auto& target : {first, last})
                {
                    if (target.isEmpty()) { QVERIFY(viewer.close()); }
                    else
                    {
                        viewer.show();
                        viewer.set_image_path(target);
                    }
                    QVERIFY(!movie || movie->state() == QMovie::NotRunning);
                    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
                    QVERIFY(movie.isNull());
                    QVERIFY(!viewer.findChild<QMovie*>());
                    QCOMPARE(viewer.current_image_path(), target);
                }
                pending.unblock();
                QVERIFY(QThreadPool::globalInstance()->waitForDone(5000));
                QCoreApplication::sendPostedEvents();
                QCOMPARE(viewer.current_image_path(), last);
                QTRY_COMPARE(viewer.findChild<QGraphicsView*>()->scene()->items().size(), last.isEmpty() ? 0 : 1);
                movie = viewer.findChild<QMovie*>();
                QCOMPARE(bool(movie), last == path);
                if (movie) { QCOMPARE(movie->state(), QMovie::Running); }
                if (last == still) { QVERIFY(viewer.windowTitle().contains("still.png (100x50)")); }
                if (last == path) { QVERIFY(viewer.windowTitle().contains("animated.gif (2x2)")); }
                watcher = viewer.findChild<QFutureWatcherBase*>();
                QVERIFY(watcher);
            }
            QVERIFY(watcher.isNull());
            QVERIFY(movie.isNull());
        }
    }
}

void correctness_test::tall_image_stays_visible()
{
    waterfall_scene scene;
    QList<image_meta> models = {{"tall.png", QSize(100, 10000)}};
    for (int i = 0; i < 80; ++i)
    {
        models.append({QString::number(i) + ".png", QSize(100, 100)});
    }
    scene.add_images(models);
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    scene.update_viewport(QRectF(0, 0, 440, 400));
    scene.update_viewport(QRectF(0, 9000, 440, 400));

    bool tall_visible = false;
    bool first_short_visible = false;
    for (auto* candidate : scene.items())
    {
        auto* item = dynamic_cast<waterfall_item*>(candidate);
        if (item == nullptr || !item->isVisible())
        {
            continue;
        }
        tall_visible |= item->get_path() == "tall.png";
        first_short_visible |= item->get_index() == 1;
    }
    QVERIFY(tall_visible);
    QVERIFY(!first_short_visible);
}

void correctness_test::item_geometry_data()
{
    QTest::addColumn<QSize>("pixel_size");
    QTest::newRow("upscale") << QSize(100, 50);
    QTest::newRow("downscale") << QSize(400, 200);
}

void correctness_test::item_geometry()
{
    QFETCH(QSize, pixel_size);
    QGraphicsScene scene;
    waterfall_item item;
    scene.addItem(&item);
    const QRectF expected(10, 20, 200, 100);
    item.bind_model({QSize(100, 50), expected}, 0, "image.png", 200, 1);
    QPixmap image(pixel_size);
    image.fill(Qt::red);
    item.set_pixmap_safe(image);
    const QRectF pixels(item.pixmap().rect());
    QCOMPARE(item.mapRectToScene(pixels), expected);

    QGraphicsSceneHoverEvent enter(QEvent::GraphicsSceneHoverEnter);
    QVERIFY(scene.sendEvent(&item, &enter));
    const QRectF hovered = item.mapRectToScene(pixels);
    QCOMPARE(hovered.center(), expected.center());
    QCOMPARE(hovered.width(), expected.width());
    QGraphicsSceneHoverEvent leave(QEvent::GraphicsSceneHoverLeave);
    QVERIFY(scene.sendEvent(&item, &leave));
    QCOMPARE(item.mapRectToScene(pixels), expected);
}

void correctness_test::main_window_switches_folders()
{
    QTemporaryDir dir;
    QStringList folders;
    for (int i = 0; i < 3; ++i)
    {
        const QString folder = dir.filePath(QString::number(i));
        QVERIFY(QDir().mkpath(folder));
        QImage image(100, 50, QImage::Format_RGB32);
        image.fill(Qt::blue);
        QVERIFY(image.save(folder + "/image10.png"));
        QVERIFY(image.save(folder + "/image2.png"));
        folders.push_back(folder);
    }
    main_window window;
    window.show();
    auto* scene = window.findChild<waterfall_scene*>();
    QVERIFY(scene != nullptr);
    for (const QString& folder : folders)
    {
        QMimeData mime;
        mime.setUrls({QUrl::fromLocalFile(folder)});
        QDragEnterEvent enter(QPoint(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
        QApplication::sendEvent(&window, &enter);
        QVERIFY(enter.isAccepted());
        QDropEvent drop(QPointF(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
        QApplication::sendEvent(&window, &drop);
        QVERIFY(drop.isAccepted());
    }
    const QStringList expected = {folders.back() + "/image2.png", folders.back() + "/image10.png"};
    QTRY_COMPARE(scene->get_all_paths().size(), expected.size());
    QCOMPARE(scene->get_all_paths()[0], expected[0]);
    QCOMPARE(scene->get_all_paths()[1], expected[1]);
    const auto loaded_latest = [scene]()
    {
        int loaded = 0;
        for (auto* candidate : scene->items())
        {
            auto* item = dynamic_cast<waterfall_item*>(candidate);
            if (item != nullptr && item->isVisible() && item->pixmap().toImage().pixelColor(0, 0) == QColor(Qt::blue))
            {
                ++loaded;
            }
        }
        return loaded == 2;
    };
    QTRY_VERIFY(loaded_latest());
    QVERIFY(window.close());
}

void correctness_test::fast_navigation()
{
    QTemporaryDir dir;
    QStringList paths;
    for (int i = 0; i < 3; ++i)
    {
        QImage image(100 + i, 50, QImage::Format_RGB32);
        image.fill(i == 2 ? Qt::blue : Qt::red);
        paths.push_back(dir.filePath(QString::number(i) + ".png"));
        QVERIFY(image.save(paths.back()));
    }
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    QRandomGenerator random(371);
    for (int count : {1, 2, 3, 30, 64})
    {
        pool_blocker blocker;
        int last = 0;
        for (int i = 0; i < count; ++i)
        {
            last = count == 30 ? i % 3 : random.bounded(3);
            viewer.set_image_path(paths[last]);
        }
        blocker.unblock();
        const auto title = QString("%1.png (%2x50)").arg(last).arg(100 + last);
        QTRY_VERIFY(viewer.windowTitle().contains(title));
        QVERIFY(QThreadPool::globalInstance()->waitForDone(5000));
        QCoreApplication::sendPostedEvents();
        QCOMPARE(scene->items().size(), 1);
        auto* item = dynamic_cast<QGraphicsPixmapItem*>(scene->items().first());
        QVERIFY(item != nullptr);
        QCOMPARE(item->pixmap().size(), QSize(100 + last, 50));
        QCOMPARE(item->pixmap().toImage().pixelColor(0, 0), QColor(last == 2 ? Qt::blue : Qt::red));
    }

    viewer.show();
    viewer.set_image_path(paths[0]);
    QVERIFY(viewer.close());
    QCOMPARE(viewer.current_image_path(), QString());
    QVERIFY(scene->items().isEmpty());
    viewer.show();
    viewer.set_image_path(paths[2]);
    QTRY_VERIFY(viewer.windowTitle().contains("2.png (102x50)"));
    QCOMPARE(scene->items().size(), 1);
}

void correctness_test::large_image_and_close()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("large.jpg");
    {
        QImage source(9000, 8000, QImage::Format_RGB32);
        QVERIFY(!source.isNull());
        source.fill(Qt::red);
        QVERIFY(source.save(path, "JPEG", 80));
    }
    auto* viewer = new image_viewer_window();
    viewer->set_image_path(path);
    QTRY_VERIFY_WITH_TIMEOUT(viewer->windowTitle().startsWith("Viewer -"), 15000);
    auto* scene = viewer->findChild<QGraphicsView*>()->scene();
    QCOMPARE(scene->items().size(), 1);
    auto* item = dynamic_cast<QGraphicsPixmapItem*>(scene->items().first());
    QVERIFY(item != nullptr);
    QVERIFY(item->pixmap().width() < 9000);
    QVERIFY(item->pixmap().width() <= 7875);
    QVERIFY(item->pixmap().height() < 8000);
    {
        const QImage decoded = item->pixmap().toImage();
        QVERIFY(decoded.sizeInBytes() <= (kMaxImageAllocMB + 1LL) * 1024 * 1024);
        QVERIFY(decoded.pixelColor(0, 0).red() > 240);
    }
    QPointer<image_viewer_window> lifetime = viewer;
    delete viewer;
    QVERIFY(lifetime.isNull());

    viewer = new image_viewer_window();
    viewer->show();
    viewer->set_image_path(path);
    QVERIFY(viewer->close());
    QCOMPARE(viewer->current_image_path(), QString());
    QVERIFY(viewer->findChild<QGraphicsView*>()->scene()->items().isEmpty());
    delete viewer;
}

void correctness_test::loader_cancel_and_clear()
{
    QTemporaryDir dir;
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    const QString first = dir.filePath("first.png");
    const QString second = dir.filePath("second.png");
    QVERIFY(image.save(first));
    QVERIFY(image.save(second));
    loader_worker worker;
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.loader->request_thumbnails({{1, first, QSize(50, 25), 1}, {2, second, QSize(50, 25), 1}});
    worker.loader->cancel_thumbnails({first});
    worker.thread.start();
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded.first().first().toULongLong(), 2);
    worker.loader->request_thumbnails({{3, first, QSize(50, 25), 1}});
    QTRY_COMPARE(loaded.size(), 2);
    QCOMPARE(loaded.last().first().toULongLong(), 3);
    QVERIFY(QMetaObject::invokeMethod(worker.loader, &image_loader::clear_cache, Qt::QueuedConnection));
    worker.loader->clear_all();
    worker.loader->request_thumbnails({{4, second, QSize(50, 25), 2}});
    QTRY_COMPARE(loaded.size(), 3);
    QCOMPARE(loaded.last().first().toULongLong(), 4);
}

void correctness_test::thumbnail_batch_changes_during_load_data()
{
    QTest::addColumn<QString>("fourth_extension");
    QTest::newRow("png") << QString(".png");
    QTest::newRow("mixed") << QString(".bmp");
}

void correctness_test::thumbnail_batch_changes_during_load()
{
    QFETCH(QString, fourth_extension);
    QTemporaryDir dir;
    QImage image(160, 80, QImage::Format_RGB32);
    image.fill(Qt::red);
    QList<load_task> tasks;
    for (quint64 id = 1; id <= 8; ++id)
    {
        const auto path = dir.filePath(QString::number(id) + (id == 4 ? fourth_extension : ".png"));
        QVERIFY(image.save(path));
        tasks.append({id, path, QSize(80, 80), 1});
    }

    image_loader loader;
    // 单路解码让事件顺序固定。
    loader.decode_pool_.setMaxThreadCount(1);
    QList<int> events;
    connect(&loader, &image_loader::thumbnail_started, &loader, [&](quint64 id) { events.append(int(id)); });
    connect(&loader, &image_loader::thumbnail_loaded, &loader, [&](quint64 id)
    {
        events.append(-int(id));
        if (id == 1)
        {
            loader.cancel_thumbnails({tasks[1].path});
            loader.prioritize_thumbnails({4, 3, 5, 6, 7, 8});
            return;
        }
        if (id != 4) { return; }
        loader.cancel_thumbnails({tasks[4].path});
        loader.prioritize_thumbnails({8, 3, 7, 6});
        QImage replacement(40, 60, QImage::Format_RGB32);
        replacement.fill(Qt::blue);
        QVERIFY(replacement.save(tasks[2].path));
    });
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    loader.request_thumbnails(tasks);
    QTRY_COMPARE(loaded.size(), 6);
    QCOMPARE(events, QList<int>({1, -1, 4, -4, 8, -8, 3, -3, 7, -7, 6, -6}));
    QCOMPARE(loaded[1][2].value<QImage>().size(), QSize(80, 40));
    const auto replaced = loaded[3][2].value<QImage>();
    QCOMPARE(replaced.size(), QSize(40, 60));
    QCOMPARE(replaced.pixelColor(0, 0), QColor(Qt::blue));
    for (const auto& cancelled : {tasks[1], tasks[4]})
    {
        QVERIFY(!QFileInfo::exists(loader.disk_cache_path(cancelled, image_version::read(cancelled.path))));
    }
}

void correctness_test::scanner_cancel_during_batch()
{
    QTemporaryDir dir;
    QImage image(2, 2, QImage::Format_RGB32);
    image.fill(Qt::blue);
    for (int i = 0; i < 501; ++i)
    {
        QVERIFY(image.save(dir.filePath(QString::number(i) + ".png")));
    }
    file_scanner scanner;
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    QSignalSpy finished(&scanner, &file_scanner::scan_finished);
    connect(&scanner, &file_scanner::images_scanned_batch, &scanner, &file_scanner::stop_scan);
    scanner.start_scan(dir.path(), scanner.stop_scan(), 0, false);
    QCOMPARE(batches.size(), 1);
    QCOMPARE(qvariant_cast<QList<image_meta>>(batches.first().first()).size(), 500);
    QVERIFY(finished.isEmpty());
}

#ifdef IMAGEVIEWER_JPEG_BANDS
void correctness_test::jpeg_band_pixels_data()
{
    QTest::addColumn<bool>("progressive");
    QTest::addColumn<int>("divisor");
    QTest::newRow("sequential") << false << 1;
    QTest::newRow("progressive") << true << 1;
    QTest::newRow("sequential-half") << false << 2;
    QTest::newRow("progressive-half") << true << 2;
    QTest::newRow("sequential-quarter") << false << 4;
    QTest::newRow("progressive-eighth") << true << 8;
}

void correctness_test::jpeg_band_pixels()
{
    QFETCH(bool, progressive);
    QFETCH(int, divisor);
    QTemporaryDir dir;
    const auto path = dir.filePath("rows.jpg");
    const QSize original(512, 12800);
    QImage source(original, QImage::Format_RGB32);
    for (int y = 0; y < source.height(); ++y)
    {
        auto* line = reinterpret_cast<QRgb*>(source.scanLine(y));
        for (int x = 0; x < source.width(); ++x) { line[x] = qRgb(x + y / 5, y / 3, x / 3 + y); }
    }
    {
        QImageWriter writer(path);
        writer.setProgressiveScanWrite(progressive);
        QVERIFY(writer.write(source));
    }
    source = {};
    const auto target = original / divisor;
    QImageReader reader(path);
    reader.setScaledSize(target);
    const auto full = reader.read();
    QCOMPARE(full.size(), target);
    image_loader loader;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    quint64 id = 0;
    jpeg_band_cache bands;
    image_file file(path, {});
    QVERIFY(file.open(QIODevice::ReadOnly));
    const auto layout = read_jpeg_layout(file);
    const auto version = image_version::read(path);
    for (const int top : {0, 1536, 768, 3328, 11264, 1024})
    {
        const QRect rows(0, top, original.width(), 1536);
        const load_task task{++id, path, target, 1, original, rows};
        QCOMPARE(bands.read(file, task, version, layout), full.copy(0, top / divisor, target.width(), rows.height() / divisor));
        loader.request_thumbnails({task});
        QTRY_COMPARE(loaded.size(), qsizetype(id));
        const auto result = loaded.last();
        QCOMPARE(result[6].toRect(), rows);
        const auto image = result[2].value<QImage>();
        QCOMPARE(image, full.copy(0, top / divisor, target.width(), rows.height() / divisor));
    }
}

void correctness_test::scrolling_retains_adjacent_rows()
{
    QGraphicsScene scene;
    waterfall_item item;
    scene.addItem(&item);
    const QSize size(731, 12000);
    const int width = 241;
    item.bind_model({size, QRectF(0, 0, width, 3956)}, 0, "strip.jpg", width, 0);
    const auto rows = [&](int y, int height) { return QRect(0, y, size.width(), height); };
    image_version version{4000, 1, 0};
    const auto deliver = [&](QRect clip, QColor color)
    {
        QPixmap pixels(width, qRound(clip.height() * qreal(width) / size.width()));
        pixels.fill(color);
        item.set_pixmap_safe(pixels, version, clip);
    };

    QCOMPARE(item.start_request(1, width, rows(0, 2048)), rows(0, 2048));
    deliver(rows(0, 2048), Qt::red);
    QCOMPARE(item.start_request(2, width, rows(1024, 2048)), rows(2048, 1024));
    deliver(rows(2048, 1024), Qt::green);
    QCOMPARE(item.start_request(3, width, rows(2048, 2048)), rows(3072, 1024));
    deliver(rows(3072, 1024), Qt::blue);
    QCOMPARE(item.displayed_region(), rows(2048, 2048));
    QCOMPARE(item.start_request(4, width, rows(1024, 2048)), rows(1024, 1024));
    deliver(rows(1024, 1024), Qt::red);
    QCOMPARE(item.displayed_region(), rows(1024, 2048));

    // 非整数缩放下，拼接处也只能看到相邻两段的像素。
    QImage rendered(width, 120, QImage::Format_RGB32);
    rendered.fill(Qt::black);
    QPainter painter(&rendered);
    scene.render(&painter, rendered.rect(), QRectF(0, 615, width, 120));
    painter.end();
    QCOMPARE(rendered.pixelColor(120, 0), QColor(Qt::red));
    QCOMPARE(rendered.pixelColor(120, 119), QColor(Qt::green));
    for (int y = 0; y < rendered.height(); ++y)
    {
        const auto color = rendered.pixelColor(120, y);
        QVERIFY(color == Qt::red || color == Qt::green);
    }

    QCOMPARE(item.start_request(5, width, rows(2048, 2048)), rows(3072, 1024));
    ++version.seconds;
    deliver(rows(3072, 1024), Qt::blue);
    QCOMPARE(item.displayed_region(), rows(3072, 1024));
    QCOMPARE(item.start_request(6, width, rows(2048, 2048)), rows(2048, 1024));
    deliver(rows(2048, 1024), Qt::green);
    QCOMPARE(item.displayed_region(), rows(2048, 2048));
    QCOMPARE(item.start_request(7, width, rows(2048, 3072)), rows(4096, 1024));
    deliver(rows(4096, 1024), Qt::blue);
    QCOMPARE(item.displayed_region(), rows(2048, 3072));
    QCOMPARE(item.start_request(8, width, rows(1024, 5120)), rows(1024, 5120));
    deliver(rows(1024, 5120), Qt::green);
    QCOMPARE(item.start_request(9, width * 2, rows(2048, 2048)), rows(2048, 2048));
}

void correctness_test::jpeg_cached_ranges()
{
    QTemporaryDir dir;
    const auto path = dir.filePath("bands.jpg");
    const QSize size(512, 12288);
    QImage input(size, QImage::Format_RGB32);
    input.fill(Qt::red);
    QPainter painter(&input);
    painter.fillRect(0, 1024, 512, 1024, Qt::blue);
    painter.end();
    QVERIFY(input.save(path));
    image_loader loader;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    const auto task = [&](int id, int y, int h) { return load_task{quint64(id), path, size / 2, 1, size, {0, y, 512, h}}; };
    const auto a = task(1, 0, 1024), b = task(2, 1024, 1024);
    loader.request_thumbnails({a, b});
    QTRY_COMPARE(loaded.size(), 2);
    loader.disk_cache_.pool_.waitForDone();
    const auto version = image_version::read(path);
    const auto whole = task(3, 512, 1024);
    loader.cache_.clear();
    loader.request_thumbnails({whole});
    QTRY_COMPARE(loaded.size(), 3);
    QCOMPARE(loaded.last()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::disk);
    const auto result = loaded.last()[2].value<QImage>();
    QCOMPARE(result.size(), QSize(256, 512));
    QVERIFY(result.pixelColor(0, 255).red() > 245);
    QVERIFY(result.pixelColor(0, 256).blue() > 245);
    QVERIFY(!QFileInfo::exists(loader.disk_cache_path(whole, version)));
    loader.cache_.clear();
    QVERIFY(QFile::remove(loader.disk_cache_path(b, version)));
    loader.request_thumbnails({task(4, 512, 1024)});
    QTRY_COMPARE(loaded.size(), 4);
    QCOMPARE(loaded.last()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::decoded);
    const auto fallback = loaded.last()[2].value<QImage>();
    QVERIFY(fallback.pixelColor(0, 128).red() > 245);
    QVERIFY(fallback.pixelColor(0, 384).blue() > 245);

    loader.clear_cache();
    loaded.clear();
    loader.request_thumbnails({task(5, 0, 1536), task(6, 1024, 1024)});
    QTRY_COMPARE(loaded.size(), 2);
    QSet<quint64> ids;
    for (const auto& result : std::as_const(loaded))
    {
        const auto id = result[0].toULongLong();
        ids.insert(id);
        QCOMPARE(result[6].toRect(), id == 5 ? task(5, 0, 1536).clip : b.clip);
        QVERIFY(!result[2].value<QImage>().isNull());
    }
    QCOMPARE(ids, QSet<quint64>({5, 6}));
    QCOMPARE(loader.pipeline_->rows.bytes(), 256 * 1024 * 4);
}

void correctness_test::jpeg_band_retry()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("gray.jpg");
    QImage image(509, 3073, QImage::Format_Grayscale8);
    for (int y = 0; y < image.height(); ++y)
    {
        auto* row = image.scanLine(y);
        for (int x = 0; x < image.width(); ++x) { row[x] = uchar((x * 7 + y * 3) % 256); }
    }
    {
        QImageWriter writer(path);
        writer.setProgressiveScanWrite(true);
        QVERIFY(writer.write(image));
    }
    const load_task task{1, path, image.size(), 1, image.size(), QRect(0, 2016, image.width(), 1057)};
    const auto expected = QImage(path).copy(task.clip).convertToFormat(QImage::Format_RGB32);
    const auto version = image_version::read(path);
    int checks = 0;
    bool cancel = false;
    image_file file(path, [&] { return cancel && ++checks >= 4; });
    QVERIFY(file.open(QIODevice::ReadOnly));
    const auto layout = read_jpeg_layout(file);
    QVERIFY(layout.progressive);
    const auto position = file.pos();
    jpeg_band_cache bands;
    cancel = true;
    QVERIFY(bands.read(file, task, version, layout).isNull());
    QCOMPARE(file.pos(), position);
    cancel = false;
    QCOMPARE(bands.read(file, task, version, layout), expected);
    QCOMPARE(file.pos(), position);
    file.close();

    QFile truncated(path);
    QVERIFY(truncated.resize(version.bytes / 2));
    QVERIFY(file.open(QIODevice::ReadOnly));
    QVERIFY(bands.read(file, task, image_version::read(path), layout).isNull());
    QCOMPARE(file.pos(), 0);
}
#endif

void correctness_test::preview_does_not_complete_request()
{
    waterfall_scene scene;
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"strip.jpg", {384, 18432}}});
    scene.layout_models(212);
    QTRY_COMPARE(scene.sceneRect().width(), 212);
    const QRectF viewport(0, 4300, 212, 300);
    scene.update_viewport(viewport);
    const auto task = requests.last().first().value<QList<load_task>>().first();
    const auto* item = dynamic_cast<waterfall_item*>(scene.itemAt(viewport.center(), QTransform()));
    QVERIFY(item);
    QImage draft(48, 128, QImage::Format_RGB32);
    draft.fill(Qt::red);
    scene.on_preview(task, draft);
    QCOMPARE(item->state(), waterfall_item::load_state::loading);
    QVERIFY(item->displayed_region().isEmpty());
    const auto center = [&]()
    {
        QImage frame(212, 300, QImage::Format_RGB32);
        QPainter painter(&frame);
        scene.render(&painter, frame.rect(), viewport);
        return frame.pixelColor(106, 150);
    };
    QCOMPARE(center(), QColor(Qt::red));
    QImage final(192, task.clip.height() / 2, QImage::Format_RGB32);
    final.fill(Qt::green);
    scene.on_image_loaded(task.id, task.path, final, task.session_id, image_loader::thumbnail_source::decoded, {}, task.clip);
    scene.on_preview(task, draft);
    QCOMPARE(item->state(), waterfall_item::load_state::ready);
    QVERIFY(item->preview_region().isEmpty());
    QCOMPARE(center(), QColor(Qt::green));
}

void correctness_test::jump_replaces_pending_band()
{
    waterfall_scene scene;
    QSignalSpy requested(&scene, &waterfall_scene::request_load_batch);
    QSignalSpy cancelled(&scene, &waterfall_scene::request_cancel_batch);
    scene.add_images({{"strip.jpg", {384, 18432}}});
    scene.layout_models(212);
    QTRY_COMPARE(scene.sceneRect().width(), 212);
    const auto last = [&]() { return requested.last().first().value<QList<load_task>>().first(); };
    scene.update_viewport({0, 10, 212, 300});
    QCOMPARE(requested.size(), 1);
    const auto top = last();
    scene.update_viewport({0, 100, 212, 300});
    QCOMPARE(requested.size(), 1);
    scene.update_viewport({0, 4300, 212, 300});
    QCOMPARE(cancelled.size(), 1);
    QCOMPARE(requested.size(), 2);
    const auto bottom = last();
    QVERIFY(bottom.id != top.id && bottom.clip.contains(QPoint(0, 8750)));
#ifdef IMAGEVIEWER_JPEG_BANDS
    QCOMPARE(bottom.clip.top() % bottom.original_size.width(), 0);
    QCOMPARE(bottom.clip.height() % bottom.original_size.width(), 0);
#endif
    QImage image(192, 300, QImage::Format_RGB32);
    image.fill(Qt::blue);
    scene.on_image_loaded(bottom.id, bottom.path, image, bottom.session_id, image_loader::thumbnail_source::decoded, {}, bottom.clip);
    image.fill(Qt::red);
    scene.on_image_loaded(top.id, top.path, image, top.session_id, image_loader::thumbnail_source::decoded, {}, top.clip);
    auto* card = dynamic_cast<waterfall_item*>(scene.itemAt(QPointF(100, 4400), QTransform()));
    QVERIFY(card);
    QCOMPARE(card->pixmap().toImage().pixelColor(50, 50), QColor(Qt::blue));
}

void correctness_test::large_sequential_band()
{
    image_header header{};
    header.size = QSize(1242, 63588);
    header.can_clip = true;
    header.jpeg.emplace();
    header.jpeg->sequential = true;
    load_task task{1, "strip.jpg", {242, 12390}, 1, header.size, {0, 48000, 1242, 4096}};
    QVERIFY(supports_band(task, header));
    task.clip.setRect(0, 0, 1242, 63588);
    QVERIFY(!supports_band(task, header));
    task.clip.setRect(0, 48000, 1242, 4096);
    header.jpeg->sequential = false;
    header.jpeg->progressive = true;
    QVERIFY(!supports_band(task, header));
}

void correctness_test::gallery_bands_data()
{
    QTest::addColumn<QString>("kind");
    for (const char* kind : {"baseline", "progressive", "rotated", "png"}) { QTest::newRow(kind) << kind; }
}

void correctness_test::gallery_bands()
{
    QFETCH(QString, kind);
    QTemporaryDir dir;
    const bool partial = kind == "baseline";
    const auto path = dir.filePath(kind == "png" ? "tall.png" : "tall.jpg");
    QImage source(384, 12288, QImage::Format_RGB32);
    const QColor colors[] = {Qt::red, Qt::green, Qt::blue};
    QPainter paint(&source);
    for (int i = 0; i < 3; ++i) { paint.fillRect(0, 4096 * i, 384, 4096, colors[i]); }
    paint.end();
    {
        QImageWriter writer(path);
        writer.setProgressiveScanWrite(kind == "progressive");
        QVERIFY(writer.write(source));
    }
    if (kind == "rotated")
    {
        QFile file(path);
        QVERIFY(file.open(QIODevice::ReadWrite));
        auto jpeg = file.readAll();
        jpeg.insert(2, QByteArray::fromHex("ffe1002245786966000049492a0008000000010012010300010000000300000000000000"));
        QVERIFY(file.seek(0));
        QCOMPARE(file.write(jpeg), jpeg.size());
        file.close();
        QCOMPARE(QImageReader(path).transformation(), QImageIOHandler::TransformationRotate180);
    }
    const auto version = image_version::read(path);
    waterfall_scene scene;
    image_loader loader;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    connect(&scene, &waterfall_scene::request_load_batch, &loader, &image_loader::request_thumbnails);
    connect(&loader, &image_loader::thumbnail_loaded, &scene, &waterfall_scene::on_image_loaded);
    scene.add_images({{path, source.size()}});
    scene.layout_models(212);
    QTRY_COMPARE(scene.sceneRect().width(), 212);
    QImageReader reader(path);
    reader.setAutoTransform(true);
    const auto reference = reader.read();
    int count = 0;
    for (int row : {0, 1, 2, 0})
    {
        const QRectF viewport(0, 10 + row * 2922, 212, 300);
        scene.update_viewport(viewport);
        if (partial || !count) { ++count; }
        QTRY_COMPARE(loaded.size(), count);
        const auto& result = loaded.last();
        const auto clip = result[6].toRect();
        QCOMPARE(clip.isEmpty(), !partial);
        const auto image = result[2].value<QImage>();
        QCOMPARE(image.width(), 192);
        if (partial)
        {
            QCOMPARE(image.height(), clip.height() / 2);
            QVERIFY(image.height() <= 1520);
            const auto task = requests.last().first().value<QList<load_task>>().first();
            auto whole = task;
            whole.clip = {};
            QVERIFY(loader.disk_cache_path(whole, version) != loader.disk_cache_path(task, version));
        }
        else { QCOMPARE(image.height(), 6144); }
        QCOMPARE(scene.thumbnail_for(path, 0, version).pixmap.isNull(), partial);
        auto* item = scene.itemAt(viewport.center(), QTransform());
        QVERIFY(item);
        QCOMPARE(item->sceneBoundingRect(), QRectF(10, 10, 192, 6144));
        QImage shown(212, 300, QImage::Format_RGB32);
        shown.fill(Qt::black);
        QPainter painter(&shown);
        scene.render(&painter, shown.rect(), viewport);
        painter.end();
        QCOMPARE(shown.pixelColor(106, 150), reference.pixelColor(192, (row * 2922 + 150) * 2));
        scene.update_viewport(viewport);
        QCOMPARE(requests.size(), count);
    }
    if (!partial) { return; }
    QCOMPARE(loaded.last()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::memory);
    scene.update_viewport(QRectF(0, 850, 212, 300));
    QTRY_COMPARE(loaded.size(), count + 1);
    QVERIFY(loaded.last()[6].toRect().isEmpty());
    QCOMPARE(loaded.last()[2].value<QImage>().size(), QSize(192, 6144));
    scene.update_viewport(QRectF(0, 3000, 212, 300));
    QCOMPARE(requests.size(), count + 1);
    scene.update_viewport(QRectF(0, 7000, 212, 300));
    scene.update_viewport(QRectF(0, 1500, 212, 300));
    QTRY_COMPARE(loaded.size(), count + 2);
    QCOMPARE(loaded.last()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::memory);
    QVERIFY(loaded.last()[6].toRect().isEmpty());
    loader.disk_cache_.pool_.waitForDone();
    loader.cache_.clear();
    scene.update_viewport(QRectF(0, 7000, 212, 300));
    scene.update_viewport(QRectF(0, 4300, 212, 300));
    QTRY_COMPARE(loaded.size(), count + 3);
    QCOMPARE(loaded.last()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::disk);
    QVERIFY(loaded.last()[6].toRect().isEmpty());
}

void correctness_test::panorama_is_requested_data()
{
    QTest::addColumn<bool>("append");
    QTest::newRow("full-layout") << false;
    QTest::newRow("incremental-layout") << true;
}

void correctness_test::panorama_is_requested()
{
    QFETCH(bool, append);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    if (append)
    {
        scene.add_images({{"square.png", QSize(100, 100)}});
        scene.layout_models(440);
        QTRY_COMPARE(scene.sceneRect().width(), 440);
    }
    scene.add_images({{"panorama.png", QSize(30000, 100)}});
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    scene.update_viewport(QRectF(0, 0, 440, 600));
    bool panorama_requested = false;
    load_task panorama_task{};
    for (const auto& request : requests)
    {
        for (const auto& task : qvariant_cast<QList<load_task>>(request.first()))
        {
            if (task.path == "panorama.png")
            {
                panorama_requested = true;
                panorama_task = task;
                QVERIFY(task.target_size.height() >= 1);
            }
        }
    }
    QVERIFY(panorama_requested);
    QImage thumbnail(panorama_task.target_size, QImage::Format_RGB32);
    thumbnail.fill(Qt::red);
    scene.on_image_loaded(panorama_task.id, panorama_task.path, thumbnail, panorama_task.session_id);
    bool visible = false;
    for (auto* candidate : scene.items())
    {
        auto* item = dynamic_cast<waterfall_item*>(candidate);
        if (item != nullptr && item->get_path() == "panorama.png" && item->isVisible())
        {
            visible = true;
            QVERIFY(item->mapRectToScene(QRectF(item->pixmap().rect())).height() >= 1);
            QCOMPARE(item->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
        }
    }
    QVERIFY(visible);
}

void correctness_test::loader_failure_finishes()
{
    loader_worker worker;
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.loader->request_thumbnails({{1, "/missing/imageviewer.png", QSize(100, 100), 7}});
    worker.thread.start();
    QTRY_COMPARE_WITH_TIMEOUT(loaded.size(), 1, 300);
    QCOMPARE(loaded.first()[3].toInt(), 7);
    QVERIFY(qvariant_cast<QImage>(loaded.first()[2]).isNull());
    QCOMPARE(qvariant_cast<image_loader::thumbnail_source>(loaded.first()[4]), image_loader::thumbnail_source::failed);
}

void correctness_test::thumbnail_size_reuse()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("sizes.jpg");
    QImage image(512, 4096, QImage::Format_RGB32);
    image.fill(Qt::green);
    QVERIFY(image.save(path));
    image_loader loader;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    using source = image_loader::thumbnail_source;
    const auto request = [&](int width, QRect clip, source expected, QRect actual)
    {
        const quint64 id = loaded.size() + 1;
        loader.request_thumbnails({{id, path, {width, width * 8}, 1, image.size(), clip}});
        QTRY_COMPARE(loaded.size(), qsizetype(id));
        QCOMPARE(loaded.last()[4].value<source>(), expected);
        QCOMPARE(loaded.last()[6].toRect(), actual);
    };
    const QRect first(0, 0, 512, 1024);
    const QRect second(0, 2048, 512, 1024);
    request(256, first, source::decoded, first);
    request(224, {0, 16, 512, 960}, source::memory, first);
    request(224, second, source::decoded, second);
    request(256, {}, source::decoded, {});
    request(224, second.adjusted(0, 16, 0, 0), source::memory, {});
    request(270, {}, source::decoded, {});
    request(270, {}, source::memory, {});
    image.fill(Qt::red);
    QVERIFY(image.save(path, "JPEG", 98));
    request(270, {}, source::decoded, {});
    request(240, {}, source::memory, {});
    QVERIFY(loaded.last()[2].value<QImage>().pixelColor(0, 0).red() > 240);
}

void correctness_test::thumbnail_source_counts()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("source.png");
    QImage image(200, 150, QImage::Format_RGB32);
    image.fill(Qt::green);
    QVERIFY(image.save(path));
    {
        loader_worker worker;
        QSignalSpy started(worker.loader, &image_loader::thumbnail_started);
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.thread.start();
        worker.loader->request_thumbnails({{1, path, QSize(80, 60), 9}});
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(qvariant_cast<image_loader::thumbnail_source>(loaded[0][4]), image_loader::thumbnail_source::decoded);
        worker.loader->request_thumbnails({{2, path, QSize(80, 60), 9}});
        QTRY_COMPARE(loaded.size(), 2);
        QCOMPARE(qvariant_cast<image_loader::thumbnail_source>(loaded[1][4]), image_loader::thumbnail_source::memory);
        QCOMPARE(started.size(), 2);
        QCOMPARE(started[1][0].toULongLong(), quint64(2));
        QCOMPARE(started[1][1].toInt(), 9);
    }
    loader_worker worker;
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.thread.start();
    worker.loader->request_thumbnails({{3, path, QSize(80, 60), 9}});
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(qvariant_cast<image_loader::thumbnail_source>(loaded[0][4]), image_loader::thumbnail_source::disk);
}

void correctness_test::foreground_is_serial()
{
    QTemporaryDir dir;
    QStringList paths;
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    for (int i = 0; i < 3; ++i)
    {
        paths.push_back(dir.filePath(QString::number(i) + ".png"));
        QVERIFY(image.save(paths.back()));
    }
    image_viewer_window viewer;
    pool_blocker blocker;
    viewer.set_image_path(paths[0]);
    auto* watcher = viewer.findChild<QFutureWatcherBase*>();
    QVERIFY(watcher != nullptr);
    QSignalSpy started(watcher, &QFutureWatcherBase::started);
    QCoreApplication::sendPostedEvents();
    viewer.set_image_path(paths[1]);
    QCoreApplication::sendPostedEvents();
    viewer.set_image_path(paths[2]);
    QCoreApplication::sendPostedEvents();
    const int submissions = started.size();
    blocker.unblock();
    QCOMPARE(submissions, 1);
    QTRY_VERIFY(viewer.windowTitle().contains("2.png (100x50)"));
}

void correctness_test::navigation_focus_data()
{
    QTest::addColumn<int>("key");
    QTest::addColumn<int>("expected");
    QTest::newRow("space") << int(Qt::Key_Space) << 2;
    QTest::newRow("backspace") << int(Qt::Key_Backspace) << 0;
    QTest::newRow("home") << int(Qt::Key_Home) << 0;
    QTest::newRow("end") << int(Qt::Key_End) << 2;
}

void correctness_test::navigation_focus()
{
    QFETCH(int, key);
    QFETCH(int, expected);
    image_viewer_window viewer;
    const QStringList paths = {"/missing/first.png", "/missing/middle.png", "/missing/last.png"};
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[1]);
    viewer.show();
    auto* view = viewer.findChild<QGraphicsView*>();
    view->setFocus();
    QTest::keyClick(view, static_cast<Qt::Key>(key));
    QCOMPARE(viewer.current_image_path(), paths[expected]);
}

void correctness_test::catalog_snapshot_is_shared()
{
    waterfall_scene scene;
    scene.add_images({{"first.png", QSize(100, 50)}});
    const auto first = scene.get_all_paths();
    const auto second = scene.get_all_paths();
    QVERIFY(first.data() == second.data());
    scene.layout_models(440);
    QTRY_VERIFY(!scene.is_laying_out_);
    scene.update_viewport(QRectF(0, 0, 440, 400));
    const auto after_layout = scene.get_all_paths();
    QVERIFY(first.data() == after_layout.data());
    scene.clear_items();
    scene.add_images({{"second.png", QSize(50, 100)}});
    QCOMPARE(first.front(), QString("first.png"));
    QCOMPARE(scene.get_all_paths().front(), QString("second.png"));
}

void correctness_test::thumbnail_budget_and_bound()
{
    loader_worker worker;
    QList<load_task> tasks;
    for (int i = 0; i < 1000; ++i)
    {
        tasks.append({static_cast<quint64>(i + 1), QString("/missing/%1.png").arg(i), QSize(100, 100), 1});
    }
    worker.loader->request_thumbnails(tasks);
    QCOMPARE(worker.loader->cache_.maxCost(), 64LL * 1024 * 1024);
    QVERIFY(worker.loader->task_queue_.size() <= 64);
}

void correctness_test::visible_requests_first()
{
    waterfall_scene scene;
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    QList<image_meta> images;
    for (int i = 0; i < 100; ++i)
    {
        images.append({QString::number(i), QSize(100, 100)});
    }
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    scene.update_viewport(QRectF(0, 1000, 440, 300));
    QVERIFY(!requests.isEmpty());
    const auto tasks = qvariant_cast<QList<load_task>>(requests.last().first());
    const int first = tasks.first().path.toInt();
    QVERIFY(first >= 8 && first <= 13);
    QVERIFY(tasks.size() <= 64);
}

void correctness_test::oversized_decode_does_not_block()
{
    QTemporaryDir dir;
    QImage image(160, 80, QImage::Format_RGB32);
    image.fill(Qt::red);
    const auto small = dir.filePath("small.png");
    // BMP 无法估算解码内存，与超大图片共用同一条通道。
    const auto exclusive = dir.filePath("exclusive.bmp");
    QVERIFY(image.save(small) && image.save(exclusive));
    image_loader loader;
    loader.clear_cache();
    QSignalSpy started(&loader, &image_loader::thumbnail_started);
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    // 用不会自行完成的任务代替正在解码的超大图片。
    loader.decoding_.insert("slow", {{1, dir.filePath("slow.jpg"), {80, 80}, 1}, {}, "slow", 1LL << 30});
    loader.request_thumbnails({{3, exclusive, {80, 80}, 1}, {2, small, {80, 80}, 1}});
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded[0][0].toULongLong(), 2);
    QTest::qWait(50);
    QCOMPARE(started.size(), 1);
    QVERIFY(loader.is_loading_);

    loader.finish_decode("slow", {}, false);
    QTRY_COMPARE(loaded.size(), 3);
    QCOMPARE(loaded[1][4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::failed);
    QCOMPARE(loaded[2][0].toULongLong(), 3);
    QCOMPARE(loaded[2][2].value<QImage>().size(), QSize(80, 40));
    QTRY_VERIFY(!loader.is_loading_);
}

void correctness_test::bounded_queue_bypass()
{
    QTemporaryDir dir;
    QImage image(160, 80, QImage::Format_RGB32);
    image.fill(Qt::red);
    const auto small = dir.filePath("shared.png");
    const auto large = dir.filePath("waiting.bmp");
    QVERIFY(image.save(small) && image.save(large));
    image_loader loader;
    loader.decode_pool_.setMaxThreadCount(4);
    QSignalSpy started(&loader, &image_loader::thumbnail_started);
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    loader.decoding_.insert("busy", {{1, dir.filePath("busy.jpg"), {80, 80}, 1}, {}, "busy", 1LL << 30});

    // 后续的小图即使全部命中缓存，也不能让队首无限等待。
    QList<load_task> tasks{{2, large, {80, 80}, 1}};
    for (quint64 id = 3; id <= 7; ++id) { tasks.append({id, small, {80, 80}, 1}); }
    loader.request_thumbnails(tasks);
    QTRY_VERIFY(loaded.size() >= 4 && !loader.load_scheduled_);
    QCOMPARE(started.size(), 4);
    for (int i = 0; i < 4; ++i) { QCOMPARE(started.at(i).first().toULongLong(), quint64(i + 3)); }

    loader.finish_decode("busy", {}, false);
    QTRY_COMPARE(loaded.size(), 7);
    QCOMPARE(started.at(4).first().toULongLong(), 2);
    QCOMPARE(started.at(5).first().toULongLong(), 7);
    QTRY_VERIFY(!loader.is_loading_);
}

void correctness_test::cancelled_decode_is_reused()
{
    QTemporaryDir dir;
    const auto path = dir.filePath("image.png");
    QImage image(80, 40, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(path));
    image_loader loader;
    loader.clear_cache();
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    const load_task task{1, path, {80, 80}, 1};
    const auto version = image_version::read(path);
    const auto key = loader.disk_cache_path(task, version);
    loader.decoding_.insert(key, {task, version, key, 0, loader.cache_generation_});
    loader.cancel_thumbnails({path});
    loader.request_thumbnails({{2, path, task.target_size, 1}});
    QTest::qWait(50);
    QCOMPARE(loaded.size(), 0);
    QCOMPARE(loader.task_queue_.size(), 1);

    loader.finish_decode(key, image, false);
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded[0][0].toULongLong(), 2);
    QCOMPARE(loaded[0][4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::memory);
    QCOMPARE(loaded[0][2].value<QImage>(), image);
    QTRY_VERIFY(!loader.is_loading_);
    loader.disk_cache_.pool_.waitForDone();
    QVERIFY(!QFileInfo::exists(key));
}

void correctness_test::decode_budget_tracks_available_memory()
{
    constexpr qint64 kMiB = 1024 * 1024;
    image_loader loader;
    loader.decode_pool_.setMaxThreadCount(4);
    loader.decode_budget_ = 16 * kMiB;
    // 即使预算缩小，队首仍能单独完成，不能永久卡住队列。
    QVERIFY(loader.has_decode_budget(64 * kMiB));
    loader.decoding_.insert("large", {{1, "large.jpg", {80, 80}, 1}, {}, "large", 64 * kMiB});
    QVERIFY(!loader.has_decode_budget(kMiB));

    loader.decode_budget_ = 80 * kMiB;
    QVERIFY(loader.has_decode_budget(16 * kMiB));
    QVERIFY(!loader.has_decode_budget(16 * kMiB + 1));
    loader.decode_budget_ = 160 * kMiB;
    QVERIFY(loader.has_decode_budget(15 * kMiB));
    QVERIFY(!loader.has_decode_budget(64 * kMiB));

    // 内存充足也不能让普通任务合计超过 36 MiB。
    loader.decoding_.clear();
    loader.decoding_.insert("regular", {{2, "regular.png", {80, 80}, 1}, {}, "regular", 18 * kMiB});
    QVERIFY(loader.has_decode_budget(18 * kMiB));
    QVERIFY(!loader.has_decode_budget(18 * kMiB + 1));
    loader.cache_.insert("cached", new QImage(512, 512, QImage::Format_RGB32), kMiB);
    QVERIFY(loader.has_decode_budget(17 * kMiB));
    QVERIFY(!loader.has_decode_budget(17 * kMiB + 1));
}

void correctness_test::decode_budget_is_bounded()
{
    constexpr qint64 kExclusive = 64 * 1024 * 1024;
    constexpr qint64 kBudget = 36 * 1024 * 1024;
    QTemporaryDir dir;
    QList<load_task> tasks;
    const auto add = [&](const QString& name) { tasks.append({quint64(tasks.size() + 1), dir.filePath(name), {60, 600}, 1}); };
    QImage deep(1500, 2400, QImage::Format_RGBA64);
    deep.fill(Qt::red);
    add("0.png");
    QVERIFY(deep.save(tasks[0].path));
    for (int i = 1; i < 6; ++i)
    {
        add(QString::number(i) + ".png");
        QVERIFY(QFile::copy(tasks[0].path, tasks.last().path));
    }
    QImage tall(1600, 16000, QImage::Format_RGB32);
    tall.fill(Qt::blue);
    for (const bool progressive : {true, false, true, false})
    {
        add(QString("%1%2.jpg").arg(progressive ? "progressive" : "baseline").arg(tasks.size()));
        QImageWriter writer(tasks.last().path);
        writer.setProgressiveScanWrite(progressive);
        QVERIFY(writer.write(tall));
    }

    image_loader loader;
    loader.clear_cache();
    qsizetype most = 0;
    connect(&loader, &image_loader::thumbnail_started, &loader, [&](quint64 id)
    {
        qint64 used = 0;
        int oversized = 0;
        for (const auto& job : loader.decoding_)
        {
            if (job.cost >= kExclusive) { ++oversized; }
            else { used += job.cost; }
            if (job.task.id == id) { QCOMPARE(job.cost >= kExclusive, job.task.path.contains("progressive")); }
        }
        QVERIFY(used <= kBudget);
        QVERIFY(loader.decoding_.size() == 1 || used + oversized * kExclusive <= loader.decode_budget_);
        QVERIFY(oversized <= 1);
        most = std::max(most, loader.decoding_.size());
    });
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    loader.request_thumbnails(tasks);
    QTRY_COMPARE_WITH_TIMEOUT(loaded.size(), tasks.size(), 20000);
    QVERIFY(most <= loader.decode_pool_.maxThreadCount());
    for (const auto& result : loaded)
    {
        QCOMPARE(result[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::decoded);
        QCOMPARE(result[2].value<QImage>().size(), result[1].toString().endsWith(".png") ? QSize(60, 96) : QSize(60, 600));
    }
}

static QImage noise_image(const QSize& size)
{
    QImage image(size, QImage::Format_RGB32);
    QRandomGenerator random(7);
    for (int y = 0; y < size.height(); ++y)
    {
        for (int x = 0; x < size.width(); ++x) { image.setPixel(x, y, 0xff000000u | random.generate()); }
    }
    return image;
}

void correctness_test::cancelled_batch_does_not_publish_partial_images()
{
    QTemporaryDir dir;
    const auto path = dir.filePath("next.png");
    const auto source = noise_image({320, 160});
    QVERIFY(source.save(path));
    image_loader loader;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    connect(&loader, &image_loader::thumbnail_started, &loader, [&](quint64 id)
    {
        if (id != 1) { return; }
        loader.clear_all();
        loader.request_thumbnails({{2, path, source.size(), 2}});
    });
    loader.request_thumbnails({{1, path, source.size(), 1}});
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded.first()[0].toULongLong(), 2);
    QCOMPARE(loaded.first()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::decoded);
    QCOMPARE(loaded.first()[2].value<QImage>(), source);
}

void correctness_test::reordering_wakes_blocked_queue_data()
{
    QTest::addColumn<bool>("cancel");
    QTest::newRow("prioritize") << false;
    QTest::newRow("cancel") << true;
}

void correctness_test::reordering_wakes_blocked_queue()
{
    QFETCH(bool, cancel);
    QTemporaryDir dir;
    QImage image(160, 80, QImage::Format_RGB32);
    image.fill(Qt::red);
    const auto small = dir.filePath("small.png");
    const auto exclusive = dir.filePath("exclusive.bmp");
    QVERIFY(image.save(small) && image.save(exclusive));
    image_loader loader;
    loader.clear_cache();
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    loader.decoding_.insert("slow", {{1, dir.filePath("slow.jpg"), {80, 80}, 1}, {}, "slow", 1LL << 30});
    // 超过向后查找的范围，重排或取消后必须立即重试。
    QList<load_task> tasks;
    for (quint64 id = 4; id < 20; ++id) { tasks.append({id, exclusive, {80, 80}, 1}); }
    tasks.append({3, small, {80, 80}, 1});
    loader.request_thumbnails(tasks);
    QTest::qWait(50);
    QCOMPARE(loaded.size(), 0);
    // 超大图片仍在解码，新的队首不应继续等它完成。
    if (cancel) { loader.cancel_thumbnails({exclusive}); }
    else { loader.prioritize_thumbnails({3, 2}); }
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded[0][0].toULongLong(), 3);
    QVERIFY(loader.decoding_.contains("slow"));
}

void correctness_test::clear_cache_during_decode_data()
{
    QTest::addColumn<QString>("scenario");
    for (const char* scenario : {"requested", "cancelled", "requested_again", "during_delivery"}) { QTest::newRow(scenario) << scenario; }
}

void correctness_test::clear_cache_during_decode()
{
    QFETCH(QString, scenario);
    QTemporaryDir dir;
    const auto image = noise_image({300, 300});
    QList<load_task> tasks;
    QStringList paths;
    for (quint64 id = 1; id <= 4; ++id)
    {
        paths.append(dir.filePath(QString::number(id) + ".png"));
        QVERIFY(image.save(paths.last()));
        tasks.append({id, paths.last(), image.size(), 1});
    }
    image_loader loader;
    loader.clear_cache();
    loader.decode_pool_.setMaxThreadCount(4);
    using origin = image_loader::thumbnail_source;
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    qsizetype pending = 0;
    // 完成通知须经事件循环，因此最后一项开始时至少有一项仍在解码。
    const auto on_start = connect(&loader, &image_loader::thumbnail_started, &loader, [&](quint64 id)
    {
        if (id != 4 || scenario == "during_delivery") { return; }
        pending = loader.decoding_.size();
        if (scenario != "requested") { loader.cancel_thumbnails(paths); }
        loader.clear_cache();
        if (scenario != "requested_again") { return; }
        loader.request_thumbnails({{5, paths.last(), image.size(), 1}});
    });
    const auto on_load = connect(&loader, &image_loader::thumbnail_loaded, &loader, [&]()
    {
        if (scenario == "during_delivery") { loader.clear_cache(); }
    });
    loader.request_thumbnails(tasks);
    QTRY_VERIFY(!loader.is_loading_);
    loader.disk_cache_.pool_.waitForDone();
    disconnect(on_start);
    disconnect(on_load);
    if (scenario != "during_delivery") { QVERIFY(pending > 0); }
    for (const auto& result : loaded)
    {
        QCOMPARE(result[4].value<origin>(), origin::decoded);
        QCOMPARE(result[2].value<QImage>(), image);
    }
    const auto cached = [&](const load_task& task)
    {
        const auto key = loader.disk_cache_path(task, image_version::read(task.path));
        return std::pair(loader.cache_.contains(key), QFileInfo::exists(key));
    };
    const std::pair empty(false, false);
    const std::pair full(true, true);
    const bool again = scenario == "requested_again";
    if (scenario == "requested" || scenario == "during_delivery") { QCOMPARE(loaded.size(), 4); }
    else if (scenario == "cancelled") { QCOMPARE(loaded.size(), 4 - pending); }
    else
    {
        // 清空后的新请求重新解码，不复用清空前的结果，并正常写入缓存。
        QCOMPARE(loaded.size(), 5 - pending);
        QCOMPARE(loaded.last()[0].toULongLong(), 5);
    }
    for (const auto& task : tasks) { QCOMPARE(cached(task), again && task.id == 4 ? full : empty); }

    loaded.clear();
    loader.request_thumbnails(tasks);
    QTRY_COMPARE(loaded.size(), 4);
    loader.disk_cache_.pool_.waitForDone();
    for (const auto& task : tasks) { QTRY_COMPARE(cached(task), full); }
}

void correctness_test::stop_discards_unfinished_decode()
{
    QTemporaryDir dir;
    const auto path = dir.filePath("image.png");
    QVERIFY(noise_image({300, 300}).save(path));
    image_loader loader;
    loader.clear_cache();
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    connect(&loader, &image_loader::thumbnail_started, &loader, [&]() { loader.stop(); });
    loader.request_thumbnails({{1, path, {300, 300}, 1}, {2, path, {200, 200}, 1}});
    QTRY_VERIFY(!loader.is_loading_);
    QCOMPARE(loaded.size(), 0);
    QVERIFY(loader.decoding_.isEmpty());
}

void correctness_test::shared_thumbnail_cache()
{
    QTemporaryDir dir;
    QFile source(dir.filePath("图 %1.jpg"));
    QVERIFY(source.open(QIODevice::WriteOnly));
    QCOMPARE(source.write("test"), 4);
    QVERIFY(source.flush());
    QVERIFY(source.setFileTime(QDateTime::fromSecsSinceEpoch(1700000000), QFileDevice::FileModificationTime));
    source.close();

    loader_worker worker;
    const QByteArray seed = "thumb-v7|64|48|4|1700000000|0|" + source.fileName().toUtf8();
    const auto key = QCryptographicHash::hash(seed, QCryptographicHash::Sha256).toHex();
    const auto cache = worker.loader->disk_cache_dir_ + "/" + QString::fromLatin1(key) + ".thumb";
    QImage image(64, 48, QImage::Format_RGBA8888);
    image.fill(QColor(255, 0, 0, 128));
    QVERIFY(image.save(cache, "PNG"));
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.loader->request_thumbnails({{1, source.fileName(), image.size(), 1}});
    worker.thread.start();
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(loaded.first()[4].value<image_loader::thumbnail_source>(), image_loader::thumbnail_source::disk);
    QCOMPARE(loaded.first()[2].value<QImage>().pixelColor(0, 0), QColor(255, 0, 0, 128));
}

void correctness_test::disk_cache_budget()
{
    QString directory;
    {
        image_loader prepare;
        prepare.clear_cache();
        directory = prepare.disk_cache_dir_;
    }
    QImage image(2, 2, QImage::Format_RGB32);
    image.fill(Qt::red);
    const auto path = [&](int i) { return directory + QString("/%1.thumb").arg(i, 64, 16, QChar('0')); };
    for (int i = 0; i < 1001; ++i)
    {
        QVERIFY(image.save(path(i), "PNG"));
    }
    QFile oldest(path(1000));
    QVERIFY(oldest.open(QIODevice::ReadWrite));
    QVERIFY(oldest.setFileTime(QDateTime::currentDateTimeUtc().addDays(-1), QFileDevice::FileModificationTime));
    oldest.close();
    const QString unrelated = directory + "/other.thumb";
    QVERIFY(image.save(unrelated, "PNG"));
    image_loader loader;
    QTRY_COMPARE(QDir(directory).entryList(QDir::Files).size(), 801);
    QVERIFY(!oldest.exists());
    loader.clear_cache();
    QCOMPARE(QDir(directory).entryList(QDir::Files), QStringList{"other.thumb"});
    QVERIFY(QFile::remove(unrelated));
}

void correctness_test::disk_cache_store_evicts_oldest_data()
{
    QTest::addColumn<QString>("order");
    for (const char* order : {"store_only", "store_first", "trim_first", "after_clear"}) { QTest::newRow(order) << order; }
}

void correctness_test::disk_cache_store_evicts_oldest()
{
    QFETCH(QString, order);
    QTemporaryDir dir;
    const auto path = [&](int i) { return dir.filePath(QString("%1.thumb").arg(i, 64, 16, QChar('0'))); };
    const auto age = [](const QString& name, int days)
    {
        QFile file(name);
        return file.open(QIODevice::ReadWrite) &&
               file.setFileTime(QDateTime::currentDateTimeUtc().addDays(-days), QFileDevice::FileModificationTime);
    };
    auto cache = std::make_unique<thumbnail_disk_cache>(dir.path());
    if (order == "after_clear") { cache->clear(); }
    for (int i = 0; i < 1000; ++i)
    {
        QFile file(path(i));
        QVERIFY(file.open(QIODevice::WriteOnly) && file.write("old") == 3);
        file.close();
        QVERIFY(age(path(i), i < 201 ? 2 : 1));
    }
    const QStringList unrelated{dir.filePath("other.thumb"), dir.filePath(QString(64, 'g') + ".thumb"),
                                dir.filePath(QString(64, 'a') + ".png")};
    for (const auto& name : unrelated)
    {
        QFile file(name);
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.close();
        QVERIFY(age(name, 9));
    }
    const auto image = noise_image({16, 16});
    if (order == "trim_first") { cache->trim_later(); }
    for (int i = 1000; i < 1010; ++i) { QVERIFY(cache->try_store(path(i), image, false)); }
    if (order == "store_first") { cache->trim_later(); }
    cache.reset();
    // 第 1001 个文件触发淘汰，留下 800 个；其余写入不再触发。
    for (int i = 0; i < 1010; ++i) { QCOMPARE(QFileInfo::exists(path(i)), i >= 201); }
    for (int i = 1000; i < 1010; ++i) { QCOMPARE(QImage(path(i), "PNG").convertToFormat(image.format()), image); }
    for (const auto& name : unrelated) { QVERIFY(QFileInfo::exists(name)); }
}

void correctness_test::shared_pixel_read_data()
{
    QTest::addColumn<bool>("cancel_first");
    QTest::newRow("shared") << false;
    QTest::newRow("first_cancelled") << true;
}

void correctness_test::shared_pixel_read()
{
    QFETCH(bool, cancel_first);
    QTemporaryDir dir;
    const auto path = dir.filePath("shared.bmp");
    const auto source = noise_image({512, 256});
    QVERIFY(source.save(path));
    const auto version = image_version::read(path);
    image_pipeline pipeline;
    QSemaphore reading, waiting, resume;
    const auto read = [&](bool first) -> QImage
    {
        bool ready = false;
        bool stopped = false;
        image_file file(path, [&]()
        {
            if (!std::exchange(ready, false)) { return stopped; }
            if (!first) { waiting.release(); return false; }
            reading.release();
            stopped = !resume.tryAcquire(1, 5000) || cancel_first;
            return stopped;
        });
        if (!file.open(QIODevice::ReadOnly)) { return {}; }
        QImageReader reader(&file);
        reader.setAutoTransform(true);
        if (reader.size() != source.size()) { return {}; }
        ready = true;
        return pipeline.read_pixels(reader, file, version, first);
    };
    auto first = std::async(std::launch::async, read, true);
    QVERIFY(reading.tryAcquire(1, 5000));
    QVERIFY(pipeline.preview_bytes() >= source.sizeInBytes());
    auto second = std::async(std::launch::async, read, false);
    QVERIFY(waiting.tryAcquire(1, 5000));
    resume.release();
    const auto a = first.get();
    const auto b = second.get();
    QCOMPARE(b, source);
    if (!cancel_first) { QCOMPARE(a.constBits(), b.constBits()); }
    QCOMPARE(pipeline.preview_bytes(), 0);

    QCOMPARE(pipeline.header(path, version).size, source.size());
    const QSize changed(180, 140);
    QVERIFY(noise_image(changed).save(path));
    QCOMPARE(pipeline.header(path, image_version::read(path)).size, changed);
}

void correctness_test::saturated_writer_keeps_delivering()
{
    QTemporaryDir dir;
    image_loader loader;
    const auto path = dir.filePath("pending.png");
    QVERIFY(noise_image({120, 120}).save(path));
    auto& budget = loader.disk_cache_.budget_;
    const int all = budget.available();
    budget.acquire(all);
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    const load_task first{1, path, {60, 60}, 1};
    const load_task second{2, path, {80, 80}, 1};
    const auto version = image_version::read(path);
    loader.request_thumbnails({first, second});
    QTRY_COMPARE(loaded.size(), 2);
    loader.clear_cache();
    loader.request_thumbnails({second});
    QTRY_COMPARE(loaded.size(), 3);
    budget.release(all);
    QTRY_VERIFY(QFileInfo::exists(loader.disk_cache_path(second, version)));
    QVERIFY(!QFileInfo::exists(loader.disk_cache_path(first, version)));
}

void correctness_test::disk_cache_pending_budget()
{
    QTemporaryDir dir;
    const auto path = [&](int i) { return dir.filePath(QString("%1.thumb").arg(i, 64, 16, QChar('0'))); };
    QImage large(2100, 2100, QImage::Format_RGB32);
    large.fill(Qt::blue);
    thumbnail_disk_cache cache(dir.path());
    const int budget = cache.budget_.available();
    // 持有写锁时任务无法完成，占用的预算保持不变。
    QMutexLocker locker(&cache.mutex_);
    QVERIFY(cache.try_store(path(0), noise_image({2, 2}), false));
    QCOMPARE(cache.budget_.available(), budget - 1);
    QVERIFY(cache.try_store(path(1), noise_image({257, 1}), false));
    QCOMPARE(cache.budget_.available(), budget - 3);
    locker.unlock();
    QVERIFY(cache.pool_.waitForDone(5000));
    QCOMPARE(cache.budget_.available(), budget);

    locker.relock();
    QVERIFY(cache.try_store(path(2), large, true));
    QCOMPARE(cache.budget_.available(), 0);
    QVERIFY(!cache.try_store(path(3), noise_image({2, 2}), false));
    locker.unlock();
    QVERIFY(cache.pool_.waitForDone(5000));
    QCOMPARE(cache.budget_.available(), budget);
    for (int i = 0; i < 3; ++i) { QVERIFY(QFileInfo::exists(path(i))); }
}

void correctness_test::disk_cache_clear_drops_pending()
{
    QTemporaryDir dir;
    const auto path = [&](int i) { return dir.filePath(QString("%1.thumb").arg(i, 64, 16, QChar('0'))); };
    const auto files = [&]() { return QDir(dir.path()).entryList(QDir::Files | QDir::Hidden); };
    const auto image = noise_image({400, 400});
    {
        thumbnail_disk_cache cache(dir.path());
        for (int i = 0; i < 20; ++i) { QVERIFY(cache.try_store(path(i), image, false)); }
        cache.clear();
        QCOMPARE(files(), QStringList());
        // 超过待写上限的单张图片也必须能写入，且清空后仍可继续使用。
        QImage large(2100, 2100, QImage::Format_RGB32);
        large.fill(Qt::blue);
        QVERIFY(cache.try_store(path(20), large, true));
        QVERIFY(cache.pool_.waitForDone(5000));
        QVERIFY(cache.try_store(path(21), image, false));
    }
    QCOMPARE(files(), QStringList({QFileInfo(path(20)).fileName(), QFileInfo(path(21)).fileName()}));
}

void correctness_test::clear_cache_after_decode()
{
    QTemporaryDir dir;
    const auto image = noise_image({300, 300});
    QList<load_task> tasks;
    for (quint64 id = 1; id <= 12; ++id)
    {
        const auto path = dir.filePath(QString::number(id) + ".png");
        QVERIFY(image.save(path));
        tasks.append({id, path, image.size(), 1});
    }
    using origin = image_loader::thumbnail_source;
    image_loader loader;
    loader.clear_cache();
    QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
    const auto cached = [&]()
    {
        return std::count_if(tasks.cbegin(), tasks.cend(), [&](const load_task& task)
        {
            return QFileInfo::exists(loader.disk_cache_path(task, image_version::read(task.path)));
        });
    };
    for (int pass = 0; pass < 2; ++pass)
    {
        loaded.clear();
        loader.request_thumbnails(tasks);
        QTRY_COMPARE(loaded.size(), tasks.size());
        for (const auto& result : loaded)
        {
            QCOMPARE(result[4].value<origin>(), origin::decoded);
            QCOMPARE(result[2].value<QImage>(), image);
        }
        if (pass == 0)
        {
            loader.clear_cache();
            QTest::qWait(50);
            QCOMPARE(cached(), 0);
        }
    }
    QTRY_COMPARE(cached(), tasks.size());
}

void correctness_test::failed_cache_write_preserves_files_data()
{
    QTest::addColumn<QByteArray>("previous");
    QTest::newRow("new") << QByteArray();
    QTest::newRow("repair") << QByteArray("broken");
}

void correctness_test::failed_cache_write_preserves_files()
{
#ifndef Q_OS_UNIX
    QSKIP("用 RLIMIT_FSIZE 模拟写入失败，仅限 Unix");
#else
    QFETCH(QByteArray, previous);
    QTemporaryDir dir;
    const QString path = dir.filePath("noise.png");
    QImage source(200, 200, QImage::Format_RGB32);
    quint32 seed = 1;
    for (int y = 0; y < source.height(); ++y)
    {
        for (int x = 0; x < source.width(); ++x)
        {
            seed = seed * 1664525u + 1013904223u;
            source.setPixel(x, y, 0xff000000u | (seed >> 8));
        }
    }
    QVERIFY(source.save(path));
    const load_task task{1, path, source.size(), 1};
    loader_worker worker;
    worker.loader->clear_cache();
    QFile cached(worker.loader->disk_cache_path(task, image_version::read(task.path)));
    if (!previous.isEmpty())
    {
        QVERIFY(cached.open(QIODevice::WriteOnly));
        QCOMPARE(cached.write(previous), previous.size());
        cached.close();
    }
    const auto files = [&cached]() { return QFileInfo(cached).dir().entryList(QDir::Files | QDir::Hidden); };
    const auto before = files();
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);

    // 文件写到 4 KiB 后失败，与磁盘写满的表现一致。
    rlimit original{};
    QCOMPARE(getrlimit(RLIMIT_FSIZE, &original), 0);
    const auto previous_handler = std::signal(SIGXFSZ, SIG_IGN);
    const auto restore = qScopeGuard([&]()
    {
        setrlimit(RLIMIT_FSIZE, &original);
        std::signal(SIGXFSZ, previous_handler);
    });
    rlimit limited = original;
    limited.rlim_cur = 4096;
    QCOMPARE(setrlimit(RLIMIT_FSIZE, &limited), 0);
    worker.loader->request_thumbnails({task});
    worker.thread.start();
    QTRY_COMPARE(loaded.size(), 1);
    worker.finish();

    QVERIFY(!qvariant_cast<QImage>(loaded.first()[2]).isNull());
    QCOMPARE(files(), before);
    if (!previous.isEmpty())
    {
        QVERIFY(cached.open(QIODevice::ReadOnly));
        QCOMPARE(cached.readAll(), previous);
    }
#endif
}

void correctness_test::thumbnail_alpha_roundtrip()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("alpha.png");
    QImage source(100, 50, QImage::Format_ARGB32_Premultiplied);
    source.fill(QColor(255, 0, 0, 128));
    QVERIFY(source.save(path));
    const load_task task{1, path, source.size(), 1};
    using origin = image_loader::thumbnail_source;
    const auto load = [&](origin expected)
    {
        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.loader->request_thumbnails({task});
        worker.thread.start();
        QTRY_COMPARE(loaded.size(), 1);
        QVERIFY(QMetaObject::invokeMethod(worker.loader, []() {}, Qt::BlockingQueuedConnection));
        QCOMPARE(loaded.first()[4].value<origin>(), expected);
        QCOMPARE(loaded.first()[2].value<QImage>(), source);
    };
    load(origin::decoded);
    load(origin::disk);

    QFile cached(image_loader().disk_cache_path(task, image_version::read(path)));
    QVERIFY(cached.open(QIODevice::WriteOnly | QIODevice::ExistingOnly));
    QCOMPARE(cached.write("broken"), 6);
    cached.close();
    load(origin::decoded);
    load(origin::disk);
}

void correctness_test::png16_thumbnail_roundtrip_data()
{
    QTest::addColumn<QByteArray>("pixel_pair");
    QTest::addColumn<bool>("transparent_tail");
    QTest::addColumn<bool>("filtered_tail");
    QTest::addColumn<bool>("check_crc");
    const auto opaque = QByteArray::fromHex("256784392a7ffffff9bfa3092653ffff");
    QTest::newRow("translucent") << QByteArray::fromHex("256784392a7fd702f9bfa30926531b7e") << false << false << true;
    QTest::newRow("opaque") << opaque << false << false << false;
    QTest::newRow("transparent-last-pixel") << opaque << true << false << false;
    QTest::newRow("filtered-last-row") << opaque << false << true << false;
}

void correctness_test::png16_thumbnail_roundtrip()
{
    QFETCH(QByteArray, pixel_pair);
    QFETCH(bool, transparent_tail);
    QFETCH(bool, filtered_tail);
    QFETCH(bool, check_crc);
    QByteArray png = QByteArray::fromHex("89504e470d0a1a0a");
    QDataStream stream(&png, QIODevice::Append);
    const auto chunk = [&](const QByteArray& type, const QByteArray& data)
    {
        const auto bytes = type + data;
        stream << quint32(data.size());
        stream.writeRawData(bytes.constData(), bytes.size());
        stream << quint32(crc32(0, reinterpret_cast<const Bytef*>(bytes.constData()), bytes.size()));
    };
    chunk("IHDR", QByteArray::fromHex("00000400000004001006000000"));
    const QColorSpace profile(QColorSpace::DisplayP3);
    chunk("iCCP", QByteArrayLiteral("ICC\0\0") + qCompress(profile.iccProfile()).mid(4));
    chunk("iTXt", QByteArrayLiteral("Title\0\0\0\0\0缩略图"));
    auto rows = ('\0' + pixel_pair.repeated(512)).repeated(1024);
    if (filtered_tail) { rows[rows.size() - (1024 * 8 + 1)] = 2; }
    if (transparent_tail) { rows.replace(rows.size() - 2, 2, QByteArray(2, '\0')); }
    const auto compressed = qCompress(rows).mid(4);
    chunk("IDAT", compressed.left(compressed.size() / 2));
    const auto idat_crc = png.size() - 1;
    chunk("IDAT", compressed.mid(compressed.size() / 2));
    chunk("IEND", {});

    const QSize target(160, 160);
    const auto expected = QImage::fromData(png).scaled(target, Qt::KeepAspectRatio, Qt::SmoothTransformation)
                              .convertToFormat(QImage::Format_ARGB32_Premultiplied);
    QVERIFY(!expected.isNull());
    QTemporaryDir dir;
    using origin = image_loader::thumbnail_source;
    for (const auto source : {origin::decoded, origin::disk, origin::failed})
    {
        if (source == origin::failed && !check_crc) { break; }
        const auto path = dir.filePath(source == origin::failed ? "corrupt.png" : "unfiltered.png");
        if (source != origin::disk)
        {
            if (source == origin::failed) { png[idat_crc] ^= 1; }
            QFile file(path);
            QVERIFY(file.open(QIODevice::WriteOnly));
            QCOMPARE(file.write(png), png.size());
        }

        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.loader->request_thumbnails({{1, path, target, 1}});
        worker.thread.start();
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(loaded.first()[4].value<origin>(), source);
        const auto image = loaded.first()[2].value<QImage>();
        if (source == origin::failed)
        {
            QVERIFY(image.isNull());
            continue;
        }
        QCOMPARE(image, expected);
        QCOMPARE(image.colorSpace(), expected.colorSpace());
        QCOMPARE(image.text("Title"), expected.text("Title"));
    }
}

void correctness_test::png16_streamed_thumbnail_matches_qt_data()
{
    QTest::addColumn<QSize>("size");
    QTest::addColumn<QSize>("target");
    QTest::addColumn<bool>("opaque");
    QTest::addColumn<bool>("filtered");
    QTest::newRow("translucent") << QSize(701, 1303) << QSize(200, 100000) << false << false;
    QTest::newRow("mixed-filters") << QSize(703, 1301) << QSize(200, 333) << false << true;
    QTest::newRow("opaque") << QSize(1303, 701) << QSize(333, 333) << true << false;
    QTest::newRow("just-below-half") << QSize(801, 803) << QSize(400, 400) << false << false;
    QTest::newRow("half") << QSize(800, 800) << QSize(400, 400) << false << false;
    QTest::newRow("tall-strip") << QSize(9, 60001) << QSize(160, 160) << false << false;
    QTest::newRow("wide-strip") << QSize(40009, 9) << QSize(160, 160) << false << false;
    // 单行就超过临时空间上限，或目标尺寸使权重表超限，均改用整图解码。
    QTest::newRow("wide-row-over-limit") << QSize(100003, 9) << QSize(160, 160) << false << false;
    QTest::newRow("wide-target-over-limit") << QSize(40009, 9) << QSize(15000, 15000) << false << false;
}

void correctness_test::png16_streamed_thumbnail_matches_qt()
{
    QFETCH(QSize, size);
    QFETCH(QSize, target);
    QFETCH(bool, opaque);
    QFETCH(bool, filtered);
    // 直接构造滤波后的字节流，用 Qt 还原的像素作为基准。
    QByteArray rows;
    for (int y = 0; y < size.height(); ++y)
    {
        rows.append(filtered ? char((y + 4) % 5) : '\0');
        for (int x = 0; x < size.width(); ++x)
        {
            const quint32 value = (x / 7 * 40503u) ^ (y / 5 * 30011u);
            const std::array<quint16, 4> pixel{quint16(value), quint16(value * 3), quint16(value * 7),
                                               quint16(opaque ? 0xffff : value * 13)};
            for (const auto channel : pixel) { rows.append(char(channel >> 8)).append(char(channel)); }
        }
    }
    const auto intact = qCompress(rows, 1).mid(4);
    auto bad_checksum = intact;
    bad_checksum.back() = char(bad_checksum.back() ^ 1);
    const std::array<std::pair<const char*, QByteArray>, 7> streams{{
        {"intact", intact},
        {"physical-size", intact},
        {"bad-checksum", bad_checksum},
        {"extra-pixel-byte", qCompress(rows + '\0', 1).mid(4)},
        {"missing-pixel-byte", qCompress(rows.chopped(1), 1).mid(4)},
        {"missing-checksum", intact.chopped(4)},
        {"truncated-stream", intact.first(intact.size() / 2)},
    }};

    QTemporaryDir dir;
    for (const auto& [name, compressed] : streams)
    {
        QByteArray png = QByteArray::fromHex("89504e470d0a1a0a");
        QDataStream stream(&png, QIODevice::Append);
        const auto chunk = [&](const QByteArray& type, const QByteArray& data)
        {
            const auto bytes = type + data;
            stream << quint32(data.size());
            stream.writeRawData(bytes.constData(), bytes.size());
            stream << quint32(crc32(0, reinterpret_cast<const Bytef*>(bytes.constData()), bytes.size()));
        };
        QByteArray header;
        QDataStream(&header, QIODevice::WriteOnly) << quint32(size.width()) << quint32(size.height());
        chunk("IHDR", header + QByteArray::fromHex("1006000000"));
        // 含物理尺寸的合法 PNG 需交给 Qt，重新申请整图预算仍只交付一次。
        if (QByteArrayView(name) == "physical-size") { chunk("pHYs", QByteArray::fromHex("00000ec400000ec401")); }
        chunk("IDAT", compressed);
        chunk("IEND", {});
        const auto path = dir.filePath(QString("%1.png").arg(name));
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        QCOMPARE(file.write(png), png.size());
        file.close();

        const auto decoded = QImage::fromData(png);
        QVERIFY2(!decoded.isNull() || compressed != intact, name);
        const auto expected = decoded.isNull() ? QImage() : decoded.scaled(target, Qt::KeepAspectRatio, Qt::SmoothTransformation)
                                                                .convertToFormat(QImage::Format_ARGB32_Premultiplied);
        loader_worker worker;
        QSignalSpy started(worker.loader, &image_loader::thumbnail_started);
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.loader->request_thumbnails({{1, path, target, 1}});
        worker.thread.start();
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(started.size(), 1);
        QVERIFY2(loaded.first()[2].value<QImage>() == expected, name);
    }
}

void correctness_test::thumbnail_alpha_downscale_data()
{
    QTest::addColumn<QSize>("size");
    QTest::addColumn<QSize>("target");
    QTest::newRow("large") << QSize(1440, 810) << QSize(160, 160);
    QTest::newRow("small") << QSize(64, 36) << QSize(17, 17);
    QTest::newRow("half") << QSize(64, 36) << QSize(32, 32);
    QTest::newRow("near-original") << QSize(64, 36) << QSize(53, 53);
}

void correctness_test::thumbnail_alpha_downscale()
{
    QFETCH(QSize, size);
    QFETCH(QSize, target);
    for (const auto format : {QImage::Format_ARGB32, QImage::Format_RGBA64})
    {
        QTemporaryDir dir;
        const QString path = dir.filePath("gradient.png");
        QImage source(size, format);
        for (int y = 0; y < source.height(); ++y)
        {
            const int green = 65535 * y / (source.height() - 1);
            for (int x = 0; x < source.width(); ++x)
            {
                const int red = 65535 * x / (source.width() - 1);
                const int alpha = x < source.width() / 2 ? 0 : 65535 - green;
                source.setPixelColor(x, y, QColor::fromRgba64(red, green, 65535 - red, alpha));
            }
        }
        QVERIFY(source.save(path));
        const QImage decoded(path);
        const auto expected = decoded.scaled(target, Qt::KeepAspectRatio, Qt::SmoothTransformation)
                                  .convertToFormat(QImage::Format_ARGB32_Premultiplied);
        QVERIFY(!expected.isNull());
        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.thread.start();
        worker.loader->request_thumbnails({{1, path, target, 1}});
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(loaded.first()[2].value<QImage>(), expected);
    }
}

void correctness_test::main_close_closes_viewer()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    main_window window;
    window.show();
    QMimeData mime;
    mime.setUrls({QUrl::fromLocalFile(path)});
    QDragEnterEvent enter(QPoint(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &enter);
    QDropEvent drop(QPointF(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &drop);
    auto* viewer = window.findChild<image_viewer_window*>();
    QVERIFY(viewer != nullptr && viewer->isVisible());
    QVERIFY(window.close());
    QVERIFY(!viewer->isVisible());
    QVERIFY(viewer->current_image_path().isEmpty());
}

void correctness_test::scanner_reports_root_error()
{
    file_scanner scanner;
    QSignalSpy failed(&scanner, &file_scanner::scan_failed);
    scanner.start_scan("/missing/imageviewer-directory", scanner.stop_scan(), 0, false);
    QCOMPARE(failed.size(), 1);
#ifdef Q_OS_UNIX
    QTemporaryDir dir;
    QVERIFY(QFile::setPermissions(dir.path(), {}));
    scanner.start_scan(dir.path(), scanner.stop_scan(), 0, false);
    QVERIFY(QFile::setPermissions(dir.path(), QFileDevice::ReadOwner | QFileDevice::WriteOwner | QFileDevice::ExeOwner));
    QCOMPARE(failed.size(), 2);
#endif
}

void correctness_test::theme_keeps_scene_items()
{
    main_window window;
    auto* theme = window.findChild<QMenu*>("theme_menu");
    QVERIFY(theme && theme->actions().size() == 4);
    auto* scene = window.findChild<waterfall_scene*>();
    const int items = scene->items().size();
    theme->actions().at(1)->trigger();
    QVERIFY(QApplication::palette().base().color().lightness() < 128);
    QCOMPARE(scene->items().size(), items);
    theme->actions().at(0)->trigger();
    QVERIFY(QApplication::palette().base().color().lightness() > 128);
    QCOMPARE(scene->items().size(), items);
}

void correctness_test::status_bar_is_compact_and_centered()
{
    main_window library;
    image_viewer_window preview(&library);
    library.resize(800, 600);
    preview.resize(800, 600);
    library.show();
    preview.show();
    QTRY_COMPARE(library.statusBar()->height(), 28);
    QTRY_COMPARE(preview.statusBar()->height(), 28);

    for (QMainWindow* window : {static_cast<QMainWindow*>(&library), static_cast<QMainWindow*>(&preview)})
    {
        auto* status = window->statusBar();
        QVERIFY(!status->isSizeGripEnabled());
        for (auto* label : status->findChildren<QLabel*>())
        {
            QVERIFY(label->alignment().testFlag(Qt::AlignVCenter));
            QCOMPARE(label->margin(), 0);
            QVERIFY(std::abs(label->geometry().center().y() - status->rect().center().y()) <= 2);
        }
    }
}

void correctness_test::theme_styles_menus_and_scrollbars()
{
    main_window window;
    auto* theme = window.findChild<QMenu*>("theme_menu");
    QVERIFY(theme != nullptr);
    theme->actions().at(0)->trigger();
    theme->actions().at(1)->trigger();
    QVERIFY(qApp->styleSheet().contains("QMenu::item:selected"));

    QMenu menu;
    menu.addAction("排序");
    menu.show();
    QTRY_VERIFY(menu.isVisible());
    const QImage menu_image = menu.grab().toImage();
    const QColor dark_surface = QApplication::palette().color(QPalette::Base);
    QCOMPARE(menu_image.pixelColor(menu_image.width() - 8, menu_image.height() / 2).rgb(), dark_surface.rgb());

    QScrollBar scrollbar(Qt::Vertical);
    scrollbar.setRange(0, 100);
    scrollbar.setPageStep(10);
    scrollbar.resize(12, 120);
    scrollbar.show();
    QTRY_VERIFY(scrollbar.isVisible());
    const QImage scrollbar_image = scrollbar.grab().toImage();
    QCOMPARE(scrollbar_image.pixelColor(0, scrollbar_image.height() - 2).rgb(), dark_surface.rgb());

    QToolTip::showText(window.mapToGlobal(QPoint(24, 24)), "提示信息", &window);
    QTRY_VERIFY(QToolTip::isVisible());
    QWidget* tooltip = nullptr;
    for (auto* top_level : QApplication::topLevelWidgets())
    {
        if (top_level->windowType() == Qt::ToolTip)
        {
            tooltip = top_level;
            break;
        }
    }
    QVERIFY(tooltip != nullptr);
    const QImage tooltip_image = tooltip->grab().toImage();
    const QColor tooltip_surface = QApplication::palette().color(QPalette::ToolTipBase);
    QCOMPARE(tooltip_image.pixelColor(tooltip_image.width() - 4, tooltip_image.height() / 2).rgb(), tooltip_surface.rgb());
    QToolTip::hideText();
}

void correctness_test::scroll_updates_during_motion()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    view.resize(440, 600);
    view.show();
    QList<image_meta> images;
    for (int i = 0; i < 200; ++i)
    {
        images.append({QString::number(i), QSize(100, 100)});
    }
    scene.add_images(images);
    scene.layout_models(view.viewport()->width());
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    QTRY_VERIFY(!requests.isEmpty());
    requests.clear();
    view.verticalScrollBar()->setValue(4000);
    QTest::qWait(40);
    QVERIFY(!requests.isEmpty());
}

void correctness_test::viewer_error_is_visible()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(600, 400, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    image_viewer_window viewer;
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    QFETCH(int, zoom);
    for (int index = 0; index < std::abs(zoom); ++index)
    {
        QVERIFY(QMetaObject::invokeMethod(&viewer, zoom < 0 ? "zoom_out" : "zoom_in"));
    }
    viewer.set_image_path("/missing/imageviewer.png");
    QTRY_COMPARE(viewer.windowTitle(), QString("加载图片失败"));
    auto* view = viewer.findChild<QGraphicsView*>();
    QCOMPARE(view->scene()->items().size(), 1);
    const QRectF visible = view->mapToScene(view->viewport()->rect()).boundingRect();
    QVERIFY(visible.contains(view->scene()->items().first()->sceneBoundingRect().center()));
}

void correctness_test::desktop_interactions()
{
    QTemporaryDir dir;
    QImage image(800, 600, QImage::Format_RGB32);
    image.fill(Qt::cyan);
    for (int index = 0; index < 80; ++index)
    {
        QVERIFY(image.save(dir.filePath(QString("image-%1.png").arg(index, 3, 10, QChar('0')))));
    }
    QFile gif(dir.filePath("animation.gif"));
    QVERIFY(gif.open(QIODevice::WriteOnly));
    gif.write(QByteArray::fromBase64(kAnimatedGif));
    gif.close();
    QByteArray bmp;
    QBuffer buffer(&bmp);
    QVERIFY(buffer.open(QIODevice::WriteOnly));
    QVERIFY(image.save(&buffer, "BMP"));
    QFile broken(dir.filePath("z-broken.bmp"));
    QVERIFY(broken.open(QIODevice::WriteOnly));
    broken.write(bmp.left(54));
    broken.close();
    main_window window;
    window.resize(800, 500);
    window.show();
    if (QGuiApplication::platformName() == "xcb")
    {
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        window.activateWindow();
        QVERIFY(QTest::qWaitForWindowActive(&window));
    }
    QMimeData mime;
    mime.setUrls({QUrl::fromLocalFile(dir.path())});
    QDragEnterEvent enter(QPoint(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &enter);
    QDropEvent drop(QPointF(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &drop);
    QVERIFY(drop.isAccepted());
    auto* scene = window.findChild<waterfall_scene*>();
    auto* view = window.findChild<waterfall_view*>();
    QVERIFY(scene != nullptr && view != nullptr);
    QTRY_COMPARE(scene->last_layout_index_, size_t(82));
    qInfo() << "Desktop" << QGuiApplication::platformName() << "DPR" << view->devicePixelRatioF();
    auto* scroll_bar = view->verticalScrollBar();
    QVERIFY(scroll_bar->maximum() > 0);
    const int scroll_middle = scroll_bar->maximum() / 2;
    scroll_bar->setValue(scroll_middle);
    view->setFocus();
    QTest::keyClick(view, Qt::Key_J);
    QVERIFY(scroll_bar->value() > scroll_middle);
    QTest::keyClick(view, Qt::Key_K);
    QCOMPARE(scroll_bar->value(), scroll_middle);
    QTest::keyClicks(view, "gg");
    QCOMPARE(scroll_bar->value(), 0);
    QTest::keyClick(view, Qt::Key_G, Qt::ShiftModifier);
    QCOMPARE(scroll_bar->value(), scroll_bar->maximum());
    const QString anchor_path = dir.filePath("image-040.png");
    QVERIFY(scene->focus_path(anchor_path));
    QTest::qWait(40);
    for (bool maximize : {true, false})
    {
        if (maximize) { window.showMaximized(); }
        else { window.showNormal(); }
        QTest::qWait(300);
        QTRY_COMPARE(qRound(scene->sceneRect().width()), view->viewport()->width());
        QTRY_VERIFY(!scene->is_laying_out_);
        const auto index = scene->image_paths_.indexOf(anchor_path);
        const QRectF visible = view->mapToScene(view->viewport()->rect()).boundingRect();
        QVERIFY2(std::abs(scene->all_models_[index].layout_rect.center().y() - visible.center().y()) < visible.height() / 4,
                 qPrintable(QString("maximized=%1 imageY=%2 viewY=%3 height=%4 width=%5").arg(maximize)
                    .arg(scene->all_models_[index].layout_rect.center().y()).arg(visible.center().y()).arg(visible.height()).arg(view->viewport()->width())));
    }
    const int index = scene->image_paths_.indexOf(anchor_path);
    QTRY_VERIFY(scene->active_items_.contains(index));
    QTRY_COMPARE(scene->active_items_[index]->state(), waterfall_item::load_state::ready);
    const QPoint point = view->mapFromScene(scene->all_models_[index].layout_rect.center());
    QVERIFY(view->viewport()->rect().contains(point));
    QTest::mouseClick(view->viewport(), Qt::LeftButton, Qt::NoModifier, point);
    QVERIFY(scene->active_items_[index]->isSelected());
    QTest::mouseDClick(view->viewport(), Qt::LeftButton, Qt::NoModifier, point);
    QTRY_VERIFY(window.findChild<image_viewer_window*>() != nullptr);
    auto* viewer = window.findChild<image_viewer_window*>();
    QVERIFY(viewer->isVisible());
    QTRY_VERIFY(viewer->windowTitle().startsWith("Viewer -"));
    QCOMPARE(viewer->current_image_path(), anchor_path);
    auto* preview = viewer->findChild<QGraphicsView*>();
    const qreal old_scale = preview->transform().m11();
    const QPointF center = preview->viewport()->rect().center();
    QWheelEvent wheel(center, preview->viewport()->mapToGlobal(center.toPoint()), QPoint(), QPoint(0, 120),
                      Qt::NoButton, Qt::ControlModifier, Qt::NoScrollPhase, false);
    QApplication::sendEvent(preview->viewport(), &wheel);
    QVERIFY(preview->transform().m11() > old_scale);
    const QRectF before = preview->scene()->items().first()->sceneBoundingRect();
    QVERIFY(QMetaObject::invokeMethod(viewer, "rotate_right"));
    const QRectF after = preview->scene()->items().first()->sceneBoundingRect();
    QCOMPARE(qRound(after.width()), qRound(before.height()));
    QTest::keyClick(preview, Qt::Key_Right);
    QTRY_COMPARE(viewer->current_image_path(), dir.filePath("image-041.png"));
    QTRY_VERIFY(viewer->windowTitle().contains("image-041.png"));
    viewer->set_image_path(gif.fileName());
    QTRY_VERIFY(viewer->findChild<QMovie*>() != nullptr);
    viewer->close();
    QTRY_VERIFY(viewer->findChild<QMovie*>() == nullptr);
    window.raise();
    window.activateWindow();
    QVERIFY(scene->focus_path(anchor_path));
    QTest::qWait(40);
    const QPoint reopen_point = view->mapFromScene(scene->all_models_[index].layout_rect.center());
    QVERIFY(view->viewport()->rect().contains(reopen_point));
    QTest::mouseClick(view->viewport(), Qt::LeftButton, Qt::NoModifier, reopen_point);
    QTest::mouseDClick(view->viewport(), Qt::LeftButton, Qt::NoModifier, reopen_point);
    QTRY_VERIFY(viewer->isVisible() && viewer->windowTitle().contains("image-040.png"));
    viewer->close();
    QVERIFY(scene->focus_path(broken.fileName()));
    const int failed_index = scene->image_paths_.indexOf(broken.fileName());
    QTRY_VERIFY(scene->active_items_.contains(failed_index));
    QTRY_COMPARE(scene->active_items_[failed_index]->state(), waterfall_item::load_state::failed);
    const QString capture = qEnvironmentVariable("IV_UI_CAPTURE");
    if (!capture.isEmpty())
    {
        window.raise();
        window.activateWindow();
        QTest::qWait(200);
        QVERIFY(window.screen()->grabWindow(window.winId()).save(capture));
    }
    window.close();
    QVERIFY(!viewer->isVisible());
}

void correctness_test::viewer_status_tracks_loading()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    image_viewer_window viewer;
    viewer.set_image_path(path);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    const auto labels = viewer.findChildren<QLabel*>();
    QVERIFY(!labels.isEmpty());
    QVERIFY(std::any_of(labels.cbegin(), labels.cend(), [](QLabel* label)
    {
        return label->text().contains("image.png");
    }));
    viewer.set_image_path("/missing/imageviewer.png");
    for (auto* label : labels)
    {
        QVERIFY2(label->text().isEmpty(), qPrintable(label->text()));
    }
    QTRY_COMPARE(viewer.windowTitle(), QString("加载图片失败"));
    for (auto* label : labels)
    {
        QVERIFY(label->text().isEmpty());
    }
}

void correctness_test::scanner_reverse_order()
{
    QTemporaryDir dir;
    QVERIFY(dir.isValid());
    QImage image(8, 4, QImage::Format_RGB32);
    image.fill(Qt::green);
    QStringList files;
    for (const QString& folder : {QString("Album"), QString("album")})
    {
        QVERIFY(QDir(dir.path()).mkpath(folder));
        for (int n : {1, 2, 10, 20, 100})
        {
            const QString path = dir.filePath(folder + QString("/photo%1.png").arg(n));
            if (QFileInfo::exists(path)) { continue; } // 大小写不敏感的文件系统
            QVERIFY(image.save(path));
            files.append(path);
        }
    }
    file_scanner scanner;
    const auto scan = [&](int mode, bool descending)
    {
        QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
        scanner.start_scan(dir.path(), scanner.stop_scan(), mode, descending);
        QStringList order;
        for (const auto& batch : batches)
        {
            const auto images = qvariant_cast<QList<image_meta>>(batch.first());
            for (const auto& entry : images) { order.append(entry.path); }
        }
        return order;
    };
    files.sort();
    for (int mode = 0; mode < 3; ++mode)
    {
        auto forward = scan(mode, false);
        std::reverse(forward.begin(), forward.end());
        QCOMPARE(scan(mode, true), forward);
        forward.sort();
        QCOMPARE(forward, files);
    }
}

void correctness_test::scanner_sort_modes_data()
{
    QTest::addColumn<int>("mode");
    QTest::addColumn<bool>("descending");
    for (int mode = 0; mode < 3; ++mode)
    {
        QTest::newRow(qPrintable(QString("%1-up").arg(mode))) << mode << false;
        QTest::newRow(qPrintable(QString("%1-down").arg(mode))) << mode << true;
    }
}

void correctness_test::scanner_sort_modes()
{
    QFETCH(int, mode);
    QFETCH(bool, descending);
    QTemporaryDir dir;
    const QString large = dir.filePath("image2.png");
    const QString small = dir.filePath("image10.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(large));
    QVERIFY(image.scaled(2, 2).save(small));
    QFile file(small);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(QFileInfo(large).lastModified().addSecs(-10), QFileDevice::FileModificationTime));
    file.close();
    file_scanner scanner;
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    scanner.start_scan(dir.path(), scanner.stop_scan(), mode, descending);
    QCOMPARE(batches.size(), 1);
    const auto images = qvariant_cast<QList<image_meta>>(batches.first().first());
    const bool large_first = mode == 0 ? !descending : descending;
    QCOMPARE(images.first().path, large_first ? large : small);
}

void correctness_test::clear_resets_scroll_range()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(440, 600);
    view.show();
    QList<image_meta> images;
    for (int index = 0; index < 100; ++index)
    {
        images.append({QString::number(index), QSize(100, 100)});
    }
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_VERIFY(view.verticalScrollBar()->maximum() > 0);
    scene.clear_items();
    QTRY_COMPARE_WITH_TIMEOUT(view.verticalScrollBar()->maximum(), 0, 300);
}

void correctness_test::reprioritize_after_scroll()
{
    loader_worker worker;
    waterfall_scene scene;
    connect(&scene, &waterfall_scene::request_load_batch, worker.loader, &image_loader::request_thumbnails, Qt::DirectConnection);
    connect(&scene, &waterfall_scene::request_cancel_batch, worker.loader, &image_loader::cancel_thumbnails, Qt::DirectConnection);
    connect(&scene, &waterfall_scene::request_prioritize_batch, worker.loader, &image_loader::prioritize_thumbnails, Qt::DirectConnection);
    QList<image_meta> images;
    for (int index = 0; index < 100; ++index)
    {
        images.append({QString::number(index), QSize(100, 100)});
    }
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    scene.update_viewport(QRectF(0, 0, 440, 300));
    scene.update_viewport(QRectF(0, 500, 440, 300));
    QVERIFY(!worker.loader->task_queue_.isEmpty());
    const int first = worker.loader->task_queue_.first().task.path.toInt();
    QVERIFY2(first >= 4 && first <= 7, qPrintable(QString("first queued index: %1").arg(first)));
}

void correctness_test::same_path_replaced_inflight()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::red);
    QVERIFY(image.save(path));
    const QDateTime modified = QFileInfo(path).lastModified();
    image_viewer_window viewer;
    viewer.set_image_path(path);
    QVERIFY(QThreadPool::globalInstance()->waitForDone(5000));
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    QFile file(path);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QVERIFY(file.setFileTime(modified.addSecs(2), QFileDevice::FileModificationTime));
    file.close();
    viewer.set_image_path(path);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    auto* scene = viewer.findChild<QGraphicsView*>()->scene();
    auto* item = dynamic_cast<QGraphicsPixmapItem*>(scene->items().first());
    QVERIFY(item != nullptr);
    QCOMPARE(item->pixmap().toImage().pixelColor(0, 0), QColor(Qt::blue));
}

void correctness_test::layout_result_is_consumed()
{
    waterfall_scene scene;
    scene.add_images({{"first.png", QSize(100, 50)}});
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440);
    const auto future = scene.layout_watcher_.future();
    QVERIFY(!future.isValid() || future.result().rects.empty());
}

void correctness_test::natural_sort_in_c_locale()
{
    const QLocale previous;
    const auto restore = qScopeGuard([previous]() { QLocale::setDefault(previous); });
    QLocale::setDefault(QLocale::c());
    QTemporaryDir dir;
    QImage image(2, 2, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(dir.filePath("image2.png")));
    QVERIFY(image.save(dir.filePath("image10.png")));
    file_scanner scanner;
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    scanner.start_scan(dir.path(), scanner.stop_scan(), 0, false);
    QCOMPARE(batches.size(), 1);
    const auto images = qvariant_cast<QList<image_meta>>(batches.first().first());
    QCOMPARE(QFileInfo(images.first().path).fileName(), QString("image2.png"));
}

void correctness_test::viewer_snapshot_is_shared()
{
    QStringList paths = {"/missing/first.png", "/missing/second.png"};
    QVERIFY(paths.isDetached());
    image_viewer_window viewer;
    viewer.set_image_list(paths);
    QVERIFY(!paths.isDetached());
    viewer.set_image_path(paths.at(0));
    QVERIFY(!paths.isDetached());
    QMetaObject::invokeMethod(&viewer, "load_next_image");
    QVERIFY(!paths.isDetached());
}

void correctness_test::thumbnail_native_size_data()
{
    QTest::addColumn<QByteArray>("format");
    for (const auto* format : {"jpg", "png", "webp", "bmp", "gif"})
    {
        QTest::newRow(format) << QByteArray(format);
    }
}

void correctness_test::thumbnail_native_size()
{
    QFETCH(QByteArray, format);
    if (!QImageReader::supportedImageFormats().contains(format))
    {
        QSKIP("当前 Qt 未安装此图片格式插件");
    }
    QTemporaryDir dir;
    const QString path = dir.filePath("small." + QString::fromLatin1(format));
    QSize expected(64, 32);
    if (format == "gif")
    {
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.write(QByteArray::fromBase64(kAnimatedGif));
        expected = QSize(2, 2);
    }
    else
    {
        QImage image(expected, QImage::Format_RGB32);
        image.fill(Qt::blue);
        QVERIFY(image.save(path));
    }
    loader_worker worker;
    QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
    worker.thread.start();
    worker.loader->request_thumbnails({{1, path, QSize(256, 128), 1}});
    QTRY_COMPARE(loaded.size(), 1);
    QCOMPARE(qvariant_cast<QImage>(loaded.first()[2]).size(), expected);
}

void correctness_test::item_uses_smooth_transform()
{
    QGraphicsScene scene;
    scene.setSceneRect(0, 0, 200, 100);
    auto* item = new waterfall_item();
    scene.addItem(item);
    item->bind_model({QSize(2, 1), QRectF(0, 0, 200, 100)}, 0, "small.png", 200, 1);
    QImage source(2, 1, QImage::Format_RGB32);
    source.setPixelColor(0, 0, Qt::red);
    source.setPixelColor(1, 0, Qt::blue);
    item->set_pixmap_safe(QPixmap::fromImage(source));
    QImage output(200, 100, QImage::Format_RGB32);
    output.fill(Qt::white);
    QPainter painter(&output);
    scene.render(&painter);
    painter.end();
    const QColor center = output.pixelColor(99, 50);
    QVERIFY2(center.red() > 0 && center.blue() > 0, qPrintable(center.name()));
}

void correctness_test::trash_fresh_data_home()
{
#ifndef Q_OS_LINUX
    QSKIP("验证 Linux XDG 回收站首次创建");
#else
    QTemporaryDir root;
    const QString data_home = root.filePath("new-data");
    const QByteArray previous = qgetenv("XDG_DATA_HOME");
    qputenv("XDG_DATA_HOME", data_home.toUtf8());
    const auto restore = qScopeGuard([previous]()
    {
        if (previous.isNull()) { qunsetenv("XDG_DATA_HOME"); }
        else { qputenv("XDG_DATA_HOME", previous); }
    });
    const QString original = root.filePath("original.png");
    const QString copies = root.filePath("copies");
    QVERIFY(QDir().mkpath(copies));
    QImage image(80, 60, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(original));
    const QString copy = copies + "/delete-copy.png";
    QVERIFY(QFile::copy(original, copy));
    QFile source(original);
    QVERIFY(source.open(QIODevice::ReadOnly));
    const QByteArray original_bytes = source.readAll();
    source.close();
    main_window window;
    window.show();
    auto* scene = window.findChild<waterfall_scene*>();
    QMimeData mime;
    mime.setUrls({QUrl::fromLocalFile(copies)});
    QDragEnterEvent enter(QPoint(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &enter);
    QDropEvent drop(QPointF(1, 1), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&window, &drop);
    QVERIFY(drop.isAccepted());
    QTRY_COMPARE(scene->get_all_paths().size(), 1);
    QVERIFY(!QFileInfo::exists(data_home));
    bool failed_dialog = false;
    QTimer confirm;
    confirm.setInterval(10);
    connect(&confirm, &QTimer::timeout, &window, [&failed_dialog]()
    {
        auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget());
        if (box == nullptr) { return; }
        if (box->windowTitle() == "移到回收站" && box->text().contains("delete-copy.png"))
        {
            box->button(QMessageBox::Yes)->click();
        }
        else if (box->windowTitle() == "移到回收站失败")
        {
            failed_dialog = true;
            box->button(QMessageBox::Ok)->click();
        }
    });
    confirm.start();
    scene->request_move_to_trash(copy);
    confirm.stop();
    QVERIFY(!failed_dialog);
    QVERIFY(!QFileInfo::exists(copy));
    const auto permissions = QFile::permissions(data_home);
    QVERIFY(permissions.testFlag(QFile::ReadOwner));
    QVERIFY(permissions.testFlag(QFile::WriteOwner));
    QVERIFY(permissions.testFlag(QFile::ExeOwner));
    QVERIFY(!(permissions & (QFile::ReadGroup | QFile::WriteGroup | QFile::ExeGroup |
                             QFile::ReadOther | QFile::WriteOther | QFile::ExeOther)));
    QTRY_VERIFY(scene->get_all_paths().isEmpty());
    const QStringList trashed = QDir(data_home + "/Trash/files").entryList(QDir::Files);
    QCOMPARE(trashed.size(), 1);
    QFile recovered(data_home + "/Trash/files/" + trashed.first());
    QVERIFY(recovered.open(QIODevice::ReadOnly));
    QCOMPARE(recovered.readAll(), original_bytes);
    QVERIFY(source.open(QIODevice::ReadOnly));
    QCOMPARE(source.readAll(), original_bytes);
#endif
}

void correctness_test::scanner_formats_data()
{
    QTest::addColumn<QByteArray>("format");
    for (const auto* format : {"jpg", "png", "bmp", "gif", "webp"})
    {
        QTest::newRow(format) << QByteArray(format);
    }
}

void correctness_test::scanner_formats()
{
    QFETCH(QByteArray, format);
    if (!QImageReader::supportedImageFormats().contains(format))
    {
        QSKIP("当前 Qt 未安装此图片格式插件");
    }
    QTemporaryDir dir;
    const QString path = dir.filePath("image." + QString::fromLatin1(format));
    QSize expected(12, 6);
    if (format == "gif")
    {
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        QVERIFY(file.write(QByteArray::fromBase64(kAnimatedGif)) > 0);
        expected = QSize(2, 2);
    }
    else
    {
        QImage image(expected, QImage::Format_RGB32);
        image.fill(Qt::blue);
        QVERIFY(image.save(path));
    }
    file_scanner scanner;
    QSignalSpy batches(&scanner, &file_scanner::images_scanned_batch);
    scanner.start_scan(dir.path(), scanner.stop_scan(), 0, false);
    QCOMPARE(batches.size(), 1);
    const auto images = qvariant_cast<QList<image_meta>>(batches.first().first());
    QCOMPARE(images.first().original_size, expected);
    image_viewer_window viewer;
    viewer.set_image_path(path);
    viewer.show();
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    auto* view = viewer.findChild<QGraphicsView*>();
    auto* item = qgraphicsitem_cast<QGraphicsPixmapItem*>(view->scene()->items().first());
    QVERIFY(item != nullptr);
    QCOMPARE(item->pixmap().size(), expected);
}

void correctness_test::jpeg_cache_roundtrip()
{
    QTemporaryDir dir;
    const QString path = dir.filePath("gradient.jpg");
    QImage image(200, 100, QImage::Format_RGB32);
    for (int y = 0; y < image.height(); ++y)
    {
        for (int x = 0; x < image.width(); ++x)
        {
            image.setPixelColor(x, y, QColor(x, y * 2, (x + y) / 2));
        }
    }
    QVERIFY(image.save(path, "JPEG", 95));
    const load_task task{1, path, image.size(), 1};
    QImage first;
    for (int pass = 0; pass < 2; ++pass)
    {
        loader_worker worker;
        QSignalSpy loaded(worker.loader, &image_loader::thumbnail_loaded);
        worker.loader->request_thumbnails({task});
        worker.thread.start();
        QTRY_COMPARE(loaded.size(), 1);
        const QImage decoded = qvariant_cast<QImage>(loaded.first()[2]);
        QCOMPARE(decoded.size(), image.size());
        QMetaObject::invokeMethod(worker.loader, []() {}, Qt::BlockingQueuedConnection);
        if (pass == 0)
        {
            first = decoded;
            const QString cached = worker.loader->disk_cache_path(task, image_version::read(task.path));
            worker.finish();
            const QByteArray format = QImageReader(cached).format();
            QVERIFY(format == "jpeg" || format == "jpg");
            continue;
        }
        qint64 error = 0;
        for (int y = 0; y < decoded.height(); ++y)
        {
            for (int x = 0; x < decoded.width(); ++x)
            {
                const QColor a = first.pixelColor(x, y);
                const QColor b = decoded.pixelColor(x, y);
                error += std::abs(a.red() - b.red()) + std::abs(a.green() - b.green()) + std::abs(a.blue() - b.blue());
            }
        }
        QVERIFY(error / (3.0 * decoded.width() * decoded.height()) < 2.0);
    }
}

void correctness_test::only_visible_requests()
{
    waterfall_scene scene;
    QList<image_meta> images;
    for (int index = 0; index < 100; ++index)
    {
        images.append({QString::number(index), QSize(100, 100)});
    }
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_VERIFY(!scene.is_laying_out_);
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    const QRectF visible(0, 500, 440, 300);
    scene.update_viewport(visible);
    QCOMPARE(requests.size(), 1);
    const auto tasks = qvariant_cast<QList<load_task>>(requests.first().first());
    QVERIFY(!tasks.isEmpty());
    for (const auto& task : tasks)
    {
        QVERIFY2(scene.all_models_[task.path.toInt()].layout_rect.intersects(visible), qPrintable(task.path));
    }
}

void correctness_test::scrolled_result_skips_old()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(440, 2000);
    view.show();
    QTRY_VERIFY(view.viewport()->height() > 1900);
    QList<image_meta> images;
    for (int index = 0; index < 1000; ++index)
    {
        images.append({QString::number(index), QSize(200, 2)});
    }
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_VERIFY(!scene.is_laying_out_);
    view.verticalScrollBar()->setValue(0);
    scene.update_viewport(view.mapToScene(view.viewport()->rect()).boundingRect());
    QVERIFY(!requests.isEmpty());
    const auto task = qvariant_cast<QList<load_task>>(requests.last().first()).first();
    requests.clear();
    view.verticalScrollBar()->setValue(4000);
    scene.on_image_loaded(task.id, task.path, QImage(), 0);
    QVERIFY(requests.isEmpty());
    scene.update_viewport(view.mapToScene(view.viewport()->rect()).boundingRect());
    QVERIFY(!requests.isEmpty());
}

void correctness_test::viewer_keeps_window_geometry()
{
    QTemporaryDir dir;
    const QString wide = dir.filePath("wide.png");
    const QString tall = dir.filePath("tall.png");
    const QString animated = dir.filePath("animated.gif");
    QImage image(1200, 600, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(wide));
    QVERIFY(image.scaled(120, 300).save(tall));
    QFile gif(animated);
    QVERIFY(gif.open(QIODevice::WriteOnly));
    QVERIFY(gif.write(QByteArray::fromBase64(kAnimatedGif)) > 0);
    gif.close();

    image_viewer_window viewer;
    viewer.resize(640, 440);
    viewer.show();
    QTest::qWait(50);
    const QRect geometry = viewer.geometry();
    viewer.set_image_list({wide, tall, animated});
    for (const QString& path : {wide, tall, animated})
    {
        viewer.set_image_path(path);
        QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
        QCOMPARE(viewer.geometry(), geometry);
    }
    viewer.close();
}

void correctness_test::viewer_rotation_shortcut()
{
    QTemporaryDir dir;
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(dir.filePath("image.png")));
    main_window window;
    window.show();
    image_viewer_window viewer(&window);
    viewer.set_image_path(dir.filePath("image.png"));
    viewer.show();
    viewer.activateWindow();
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    auto* preview = viewer.findChild<QGraphicsView*>();
    preview->setFocus();
    QTest::qWait(50);
    QTest::keyClick(preview, Qt::Key_L, Qt::ControlModifier);
    QTRY_COMPARE(qRound(preview->scene()->sceneRect().width()), 50);
}

void correctness_test::open_selected_with_keyboard_data()
{
    QTest::addColumn<int>("key");
    QTest::newRow("return") << int(Qt::Key_Return);
    QTest::newRow("enter") << int(Qt::Key_Enter);
    QTest::newRow("space") << int(Qt::Key_Space);
}

void correctness_test::open_selected_with_keyboard()
{
    QFETCH(int, key);
    QTemporaryDir dir;
    const QString path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    main_window window;
    window.show();
    window.activateWindow();
    QVERIFY(drop_folder(window, dir.path()));
    auto* scene = window.findChild<waterfall_scene*>();
    auto* view = window.findChild<waterfall_view*>();
    QTRY_COMPARE(scene->get_all_paths().size(), 1);
    QTRY_VERIFY(scene->focus_path(path));
    view->setFocus();
    QTest::qWait(50);
    QTest::keyClick(view, static_cast<Qt::Key>(key));
    QTRY_VERIFY(window.findChild<image_viewer_window*>() != nullptr);
    auto* viewer = window.findChild<image_viewer_window*>();
    QVERIFY(viewer->isVisible());
    QVERIFY(viewer->windowFlags().testFlag(Qt::FramelessWindowHint));
    QCOMPARE(viewer->current_image_path(), path);
}

void correctness_test::viewer_wheel_zoom_data()
{
    QTest::addColumn<QPoint>("angle");
    QTest::addColumn<QPoint>("pixels");
    QTest::addColumn<int>("phase");
    QTest::addColumn<bool>("control");
    QTest::addColumn<double>("factor");
    QTest::newRow("angle-up") << QPoint(0, 120) << QPoint() << int(Qt::NoScrollPhase) << true << 1.2;
    QTest::newRow("angle-down") << QPoint(0, -120) << QPoint() << int(Qt::NoScrollPhase) << true << 1.0 / 1.2;
    QTest::newRow("horizontal-left") << QPoint(-120, 0) << QPoint() << int(Qt::NoScrollPhase) << true << 1.0;
    QTest::newRow("horizontal-right") << QPoint(120, 0) << QPoint() << int(Qt::NoScrollPhase) << true << 1.0;
    QTest::newRow("zero-begin") << QPoint() << QPoint() << int(Qt::ScrollBegin) << true << 1.0;
    QTest::newRow("zero-end") << QPoint() << QPoint() << int(Qt::ScrollEnd) << true << 1.0;
    QTest::newRow("zero-update") << QPoint() << QPoint() << int(Qt::ScrollUpdate) << true << 1.0;
    QTest::newRow("pixel-up") << QPoint() << QPoint(0, 12) << int(Qt::ScrollUpdate) << true << std::pow(1.2, 0.2);
    QTest::newRow("pixel-down") << QPoint() << QPoint(0, -12) << int(Qt::ScrollUpdate) << true << std::pow(1.2, -0.2);
    QTest::newRow("touchpad-step") << QPoint(0, 12) << QPoint() << int(Qt::ScrollUpdate) << true << std::pow(1.2, 0.1);
    QTest::newRow("pixel-horizontal") << QPoint() << QPoint(12, 0) << int(Qt::ScrollUpdate) << true << 1.0;
    QTest::newRow("pan-angle") << QPoint(0, 120) << QPoint() << int(Qt::NoScrollPhase) << false << 1.0;
    QTest::newRow("pan-pixel") << QPoint() << QPoint(0, 12) << int(Qt::ScrollUpdate) << false << 1.0;
    QTest::newRow("angle-priority") << QPoint(0, 120) << QPoint(0, -12) << int(Qt::ScrollUpdate) << true << 1.2;
    QTest::newRow("diagonal") << QPoint(120, 120) << QPoint() << int(Qt::ScrollUpdate) << true << 1.2;
}

void correctness_test::viewer_wheel_zoom()
{
    QFETCH(QPoint, angle);
    QFETCH(QPoint, pixels);
    QFETCH(int, phase);
    QFETCH(bool, control);
    QFETCH(double, factor);
    QTemporaryDir dir;
    QImage image(80, 60, QImage::Format_RGB32);
    image.fill(Qt::cyan);
    const QString path = dir.filePath("image.png");
    QVERIFY(image.save(path));
    image_viewer_window viewer;
    viewer.resize(700, 520);
    viewer.show();
    viewer.set_image_path(path);
    QTRY_VERIFY(viewer.windowTitle().startsWith("Viewer -"));
    auto* view = viewer.findChild<QGraphicsView*>();
    const qreal before = view->transform().m11();
    const QPointF center = view->viewport()->rect().center();
    QWheelEvent wheel(center, view->viewport()->mapToGlobal(center.toPoint()), pixels, angle,
                      Qt::NoButton, control ? Qt::ControlModifier : Qt::NoModifier,
                      static_cast<Qt::ScrollPhase>(phase), false);
    QApplication::sendEvent(view->viewport(), &wheel);
    QCOMPARE(view->transform().m11() / before, factor);
    QCOMPARE(viewer.current_image_path(), path);
}

void correctness_test::viewer_mouse_navigation()
{
    image_viewer_window viewer;
    const QStringList paths = {"/missing/first.png", "/missing/middle.png", "/missing/last.png"};
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[1]);
    viewer.show();
    auto* viewport = viewer.findChild<QGraphicsView*>()->viewport();
    QTest::mouseClick(viewport, Qt::BackButton);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    QTest::mouseClick(viewport, Qt::BackButton);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    QTest::mouseClick(viewport, Qt::ForwardButton);
    QCOMPARE(viewer.current_image_path(), paths[1]);
    auto* view = viewer.findChild<QGraphicsView*>();
    QTest::keyClick(view, Qt::Key_H);
    QCOMPARE(viewer.current_image_path(), paths[0]);
    QTest::keyClick(view, Qt::Key_L);
    QCOMPARE(viewer.current_image_path(), paths[1]);
}

void correctness_test::context_sort_controls()
{
    QTemporaryDir dir;
    const QString small = dir.filePath("z-small.png");
    const QString large = dir.filePath("a-large.png");
    QImage image(800, 600, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(large));
    QVERIFY(image.scaled(80, 60).save(small));
    QVERIFY(QFileInfo(small).size() < QFileInfo(large).size());
    main_window window;
    window.resize(640, 480);
    window.show();
    QVERIFY(window.findChild<QToolButton*>("sort_options") == nullptr);
    QTest::qWait(50);
    QVERIFY(window.findChild<QToolButton*>("theme_toggle") == nullptr);
    QVERIFY(drop_folder(window, dir.path()));
    auto* scene = window.findChild<waterfall_scene*>();
    QTRY_COMPARE(scene->get_all_paths().size(), 2);
    auto choose_sort = [scene, &window](const QString& label)
    {
        bool found = false;
        QTimer::singleShot(0, [&]()
        {
            auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
            QVERIFY(menu != nullptr);
            auto* sort_menu = window.findChild<QMenu*>("sort_menu");
            QVERIFY(sort_menu && menu->actions().contains(sort_menu->menuAction()));
            for (auto* action : sort_menu->actions())
            {
                if (action->text() == label)
                {
                    action->trigger();
                    found = true;
                    break;
                }
            }
            menu->close();
        });
        QGraphicsSceneContextMenuEvent event(QEvent::GraphicsSceneContextMenu);
        event.setScenePos(QPointF(1, 1));
        event.setScreenPos(QPoint(40, 40));
        scene->contextMenuEvent(&event);
        return found;
    };
    QVERIFY(choose_sort("文件大小"));
    QTRY_COMPARE(scene->get_all_paths().value(0), small);
    QVERIFY(choose_sort("倒序"));
    QTRY_COMPARE(scene->get_all_paths().value(0), large);
}

void correctness_test::compact_preview_controls()
{
    image_viewer_window viewer;
    QStringList paths;
    for (int index = 0; index < 10000; ++index)
    {
        paths.append(QString("/missing/%1.png").arg(index));
    }
    viewer.set_image_list(paths);
    viewer.set_image_path(paths[5000]);
    viewer.resize(640, 440);
    viewer.show();
    QTest::qWait(50);
    QToolButton* back = nullptr;
    for (auto* button : viewer.findChildren<QToolButton*>())
    {
        if (button->text() == "图库") { back = button; }
        QVERIFY(button->text() != "更多");
    }
    QVERIFY(back != nullptr);
    auto* toolbar = viewer.findChild<QToolBar*>("preview_toolbar");
    QVERIFY(toolbar != nullptr);
    qInfo() << "Preview toolbar" << toolbar->sizeHint() << "window" << viewer.size()
            << "DPR" << viewer.devicePixelRatioF();
    viewer.resize(420, 320);
    auto* play = viewer.findChild<QToolButton*>("preview_play");
    QTRY_VERIFY(play && play->isVisible() && viewer.rect().contains(play->mapTo(&viewer, play->rect().bottomRight())));
    auto* menu = viewer.findChild<QMenu*>("preview_context");
    QVERIFY(menu);
    QVERIFY(menu->actions().contains(play->defaultAction()));
    QStringList top, nested;
    for (auto* action : menu->actions())
    {
        if (action->isSeparator()) { continue; }
        top.append(action->text());
        QVERIFY(!action->isIconVisibleInMenu());
        QVERIFY(!action->isShortcutVisibleInContextMenu());
        if (auto* child = action->menu())
        {
            for (auto* item : child->actions())
            {
                QVERIFY(!item->menu());
                if (!item->shortcut().isEmpty()) { QVERIFY(!item->isShortcutVisibleInContextMenu()); }
                nested.append(item->text());
            }
        }
    }
    QCOMPARE(top, QStringList({"全屏", "缩放", "旋转与翻转", "幻灯片", "播放设置",
                               "复制路径", "定位文件", "主题", "移到回收站"}));
    for (const auto* command : {"缩小", "放大", "适应窗口", "1:1", "适应宽度", "左转", "右转",
                                "水平翻转", "垂直翻转", "自定义…", "循环播放"})
    {
        QCOMPARE(nested.count(command), 1);
    }
    QTest::mouseClick(back, Qt::LeftButton);
    QVERIFY(!viewer.isVisible());
}

void correctness_test::custom_header_data()
{
    QTest::addColumn<bool>("preview");
    QTest::newRow("library") << false;
    QTest::newRow("preview") << true;
}

void correctness_test::custom_header()
{
    QFETCH(bool, preview);
    std::unique_ptr<QMainWindow> window;
    if (preview) { window = std::make_unique<image_viewer_window>(); }
    else { window = std::make_unique<main_window>(); }
    window->resize(640, 440);
    window->show();
    window->activateWindow();
    QTest::qWait(50);
    QVERIFY(window->windowFlags().testFlag(Qt::FramelessWindowHint));
    QVERIFY(window->findChildren<QLineEdit*>().isEmpty());
    auto* header = window->findChild<QWidget*>("window_title_bar");
    QVERIFY(header != nullptr);
    for (auto* button : header->findChildren<QToolButton*>())
    {
        if (button->objectName() == "qt_toolbar_ext_button") { continue; }
        QVERIFY2(!button->icon().isNull() || !button->text().isEmpty(), qPrintable(button->objectName()));
        QVERIFY2(!button->accessibleName().isEmpty(), qPrintable(button->text()));
        QVERIFY2(!button->toolTip().isEmpty(), qPrintable(button->accessibleName()));
        QVERIFY2(button->focusPolicy() & Qt::TabFocus, qPrintable(button->accessibleName()));
    }
    auto* maximize = header->findChild<QToolButton*>("window_maximize");
    auto* minimize = header->findChild<QToolButton*>("window_minimize");
    auto* close = header->findChild<QToolButton*>("window_close");
    QVERIFY(maximize != nullptr && minimize != nullptr && close != nullptr);
    QTest::mouseClick(maximize, Qt::LeftButton);
    QTRY_VERIFY(window->isMaximized());
    QCOMPARE(maximize->toolTip(), QString("还原"));
    QTest::mouseDClick(header, Qt::LeftButton, Qt::NoModifier, QPoint(4, 4));
    QTRY_VERIFY(!window->isMaximized());
    QTest::mouseClick(minimize, Qt::LeftButton);
    QTRY_VERIFY(window->isMinimized());
    window->showNormal();
    QTest::qWait(50);
    QTest::mouseClick(close, Qt::LeftButton);
    QVERIFY(!window->isVisible());
}

void correctness_test::header_follows_theme()
{
    main_window library;
    image_viewer_window preview(&library);
    library.resize(640, 440);
    preview.resize(640, 440);
    library.show();
    preview.show();
    auto* theme = library.findChild<QMenu*>("theme_menu");
    QVERIFY(theme != nullptr);
    for (bool dark : {false, true, false})
    {
        theme->actions().at(dark ? 1 : 0)->trigger();
        QCoreApplication::processEvents();
        for (QMainWindow* window : {static_cast<QMainWindow*>(&library), static_cast<QMainWindow*>(&preview)})
        {
            auto* header = window->findChild<QWidget*>("window_title_bar");
            QVERIFY(header != nullptr);
            const QImage image = header->grab().toImage();
            QCOMPARE(image.pixelColor(image.width() / 2, qRound(2 * header->devicePixelRatioF())).rgb(),
                     QApplication::palette().color(QPalette::Window).rgb());
        }
    }
}

void correctness_test::classic_themes_follow_both_windows()
{
    QSettings settings("gyl30", "ImageViewer");
    QVariantMap original;
    for (const auto& key : settings.allKeys()) { original.insert(key, settings.value(key)); }
    const auto restore = qScopeGuard([&, previous = current_theme()]()
    {
        apply_app_theme(previous);
        for (const auto& key : settings.allKeys())
        {
            if (!original.contains(key)) { settings.remove(key); }
        }
        for (auto it = original.cbegin(); it != original.cend(); ++it) { settings.setValue(it.key(), it.value()); }
    });
    settings.remove("main_window/classic_theme");
    settings.setValue("main_window/dark_theme", true);
    QTemporaryDir dir;
    const QString path = dir.filePath("photo.png");
    QImage image(80, 60, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));

    main_window library;
    QCOMPARE(current_theme(), app_theme::dark);
    library.show();
    auto* gallery_menu = library.findChild<QMenu*>("theme_menu");
    library.open_path(path, false);
    auto* preview = library.findChild<image_viewer_window*>();
    QVERIFY(preview != nullptr);
    auto* preview_menu = preview->findChild<QMenu*>("theme_menu");
    QVERIFY(gallery_menu != nullptr && preview_menu != nullptr);
    for (auto* menu : {gallery_menu, preview_menu})
    {
        QStringList keys;
        for (auto* action : menu->actions()) { keys.append(action->text()); }
        QCOMPARE(keys, QStringList({"浅色", "深色", "Windows XP", "Mac OS X 10.6"}));
    }
    for (bool mac : {false, true})
    {
        auto* menu = mac ? preview_menu : gallery_menu;
        auto* other = mac ? gallery_menu : preview_menu;
        const int index = mac ? 3 : 2;
        menu->actions().at(index)->trigger();
        other->popup(QPoint(20, 20));
        for (int i = 0; i < 4; ++i) { QCOMPARE(other->actions().at(i)->isChecked(), i == index); }
        other->hide();
        QCOMPARE(saved_theme(), mac ? app_theme::mac : app_theme::xp);
        QCOMPARE(QApplication::palette().color(QPalette::Window), QColor(mac ? "#e8e8e8" : "#ece9d8"));
        QCoreApplication::processEvents();
        for (QMainWindow* window : {static_cast<QMainWindow*>(&library), static_cast<QMainWindow*>(preview)})
        {
            auto* close = window->menuWidget()->findChild<QToolButton*>("window_close");
            auto* minimize = window->menuWidget()->findChild<QToolButton*>("window_minimize");
            auto* maximize = window->menuWidget()->findChild<QToolButton*>("window_maximize");
            QVERIFY(close && minimize && maximize);
            QCOMPARE(window->contentsMargins().left(), mac ? 1 : 3);
            const int x = close->mapTo(window, QPoint()).x();
            QCOMPARE(x < window->width() / 2, mac);
            QVERIFY(minimize->x() < maximize->x());
            QVERIFY(mac ? close->x() < minimize->x() : close->x() > maximize->x());
        }
        for (auto* view : library.findChildren<QGraphicsView*>())
        {
            QCOMPARE(view->backgroundBrush(), QApplication::palette().base());
        }
        QCOMPARE(preview->current_image_path(), path);
    }
    library.close();
    QCOMPARE(settings.value("main_window/dark_theme"), QVariant(true));
    main_window reopened;
    QCOMPARE(current_theme(), app_theme::mac);
    reopened.findChild<QMenu*>("theme_menu")->actions().first()->trigger();
    QCOMPARE(current_theme(), app_theme::light);
    QCOMPARE(saved_theme(), app_theme::light);
}

void correctness_test::night_mode_restores_light_theme()
{
    QSettings settings("gyl30", "ImageViewer");
    const QStringList keys{"main_window/last_system_dark", "main_window/previous_classic_theme",
                           "main_window/classic_theme", "main_window/dark_theme"};
    QVariantMap saved;
    for (const auto& key : keys) { saved.insert(key, settings.value(key)); }
    const auto restore = qScopeGuard([&, original = current_theme()]()
    {
        apply_app_theme(original);
        for (const auto& key : keys)
        {
            if (saved.value(key).isValid()) { settings.setValue(key, saved.value(key)); }
            else { settings.remove(key); }
        }
    });
    const auto notify = [](bool dark)
    {
        if (auto theme = system_theme_changed(dark)) { apply_app_theme(*theme); }
    };
    apply_app_theme(app_theme::light);
    settings.remove("main_window/dark_theme");
    apply_app_theme();
    QCOMPARE(current_theme(), app_theme::light);
    QVERIFY(!settings.contains("main_window/dark_theme"));
    apply_app_theme(app_theme::light);
    QCOMPARE(settings.value("main_window/dark_theme"), QVariant(false));

    for (const auto daylight : {app_theme::light, app_theme::xp, app_theme::mac})
    {
        settings.remove("main_window/last_system_dark");
        apply_app_theme(daylight);
        notify(true);
        QCOMPARE(current_theme(), app_theme::dark);
        apply_app_theme();
        notify(true);
        QCOMPARE(current_theme(), app_theme::dark);
        notify(false);
        QCOMPARE(current_theme(), daylight);
        QCOMPARE(saved_theme(), daylight);

        notify(true);
        apply_app_theme(app_theme::xp);
        notify(true);
        QCOMPARE(current_theme(), app_theme::xp);
        apply_app_theme(app_theme::dark);
        notify(false);
        QCOMPARE(current_theme(), app_theme::xp);
    }
}

void correctness_test::keyboard_context_menu_data()
{
    QTest::addColumn<bool>("preview");
    QTest::newRow("preview") << true;
    QTest::newRow("gallery") << false;
}

void correctness_test::keyboard_context_menu()
{
    QFETCH(bool, preview);
    std::unique_ptr<QMainWindow> window;
    if (preview) { window = std::make_unique<image_viewer_window>(); }
    else { window = std::make_unique<main_window>(); }
    window->resize(380, 440);
    window->show();
    window->activateWindow();
    QVERIFY(QTest::qWaitForWindowActive(window.get()));
    QVERIFY(!window->findChild<QToolButton*>("more_menu"));
    auto* menu = window->findChild<QMenu*>(preview ? "preview_context" : "gallery_context");
    QVERIFY(menu);
    for (int width : {380, 960})
    {
        window->resize(width, 440);
        QTest::keyClick(window.get(), Qt::Key_F10, Qt::ShiftModifier);
        QTRY_VERIFY(menu->isVisible());
        QTest::keyClick(menu, Qt::Key_Escape);
        QTRY_VERIFY(!menu->isVisible());
        QVERIFY(window->isVisible());
    }
}

void correctness_test::directory_context()
{
    QTemporaryDir dir;
    const QString folder = dir.filePath("城市与春天");
    QVERIFY(QDir().mkdir(folder));
    main_window window;
    window.resize(640, 440);
    window.show();
    QVERIFY(drop_folder(window, folder));
    QTRY_VERIFY([&]()
    {
        for (auto* label : window.statusBar()->findChildren<QLabel*>())
        {
            if (label->text().contains("城市与春天") && label->text().contains("没有")) { return true; }
        }
        return false;
    }());
    QVERIFY(window.findChildren<QLineEdit*>().isEmpty());
    QCOMPARE(window.width(), 640);
    const QString long_folder = dir.filePath("长目录" + QString(40, QChar(0x56fe)));
    QVERIFY(QDir().mkdir(long_folder));
    const QString name = QString(60, QChar(0x56fe)) + ".png";
    const QString path = QDir(long_folder).filePath(name);
    QImage image(80, 60, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(path));
    QVERIFY(drop_folder(window, long_folder));
    auto* scene = window.findChild<waterfall_scene*>();
    QTRY_COMPARE(scene->last_layout_index_, size_t(1));
    QVERIFY(scene->focus_path(path));
    QTest::qWait(50);
    QCOMPARE(window.width(), 640);
    auto* view = scene->views().first();
    QCOMPARE(view->mapFromScene(QPointF(0, 0)).y(), 0);
    auto* copy = window.findChild<QAction*>("gallery_copy_path");
    QVERIFY(copy);
    QSignalSpy copied(scene, &waterfall_scene::path_copied);
    window.resize(960, 480);
    QTRY_VERIFY(copy->isVisible());
    copy->trigger();
    QCOMPARE(copied.count(), 1);
    window.resize(380, 480);
    auto* toolbar = window.findChild<QToolBar*>("browse_toolbar");
    QVERIFY(toolbar);
    QTRY_VERIFY(toolbar->widgetForAction(copy)->isVisible());
    scene->clearSelection();
    QTRY_VERIFY(!copy->isVisible());
}

void correctness_test::gallery_toolbar_actions()
{
    main_window window;
    auto* toolbar = window.findChild<QToolBar*>("browse_toolbar");
    auto* gallery = window.findChild<QMenu*>("gallery_context");
    QVERIFY(toolbar && gallery);
    auto* open = window.findChild<QAction*>("gallery_open");
    QVERIFY(open && open->icon().isNull());
    QCOMPARE(gallery->actions().count(open), 1);
    window.show();
    for (int width : {960, 380})
    {
        window.resize(width, 480);
        for (auto* action : gallery->actions())
        {
            QVERIFY(!toolbar->actions().contains(action));
        }
        for (auto* button : toolbar->findChildren<QToolButton*>())
        {
            if (button->objectName() == "qt_toolbar_ext_button") { continue; }
            QCOMPARE(button->text(), QString("复制图片路径"));
        }
    }
    const QIcon app_icon(":/icons/app.svg");
    QVERIFY(!app_icon.pixmap(64, 64).isNull());
    auto* scene = window.findChild<waterfall_scene*>();
    auto* sort = gallery->findChild<QMenu*>("sort_menu");
    QVERIFY(sort);
    QSignalSpy requested(scene, &waterfall_scene::request_sort);
    sort->popup(QPoint(50, 50));
    sort->actions().at(2)->trigger();
    sort->hide();
    QCOMPARE(requested.count(), 1);
    QCOMPARE(requested.first().first().toInt(), 2);
}

void correctness_test::preview_toolbar_actions()
{
    image_viewer_window preview;
    preview.resize(1000, 600);
    preview.show();
    auto* toolbar = preview.findChild<QToolBar*>("preview_toolbar");
    QVERIFY(toolbar);
    for (const auto& name : {"适应窗口", "1:1", "适应宽度", "左转", "右转", "幻灯片", "全屏", "复制路径", "定位文件"})
    {
        QToolButton* found = nullptr;
        for (auto* button : toolbar->findChildren<QToolButton*>())
        {
            if (button->defaultAction() && button->defaultAction()->text() == name) { found = button; }
        }
        QVERIFY2(found && found->isVisible(), name);
        if (QString(name) == "1:1" || QString(name) == "适应宽度" || QString(name) == "适应窗口")
        {
            QTest::mouseClick(found, Qt::LeftButton);
            QVERIFY(found->isChecked());
        }
    }
    auto* interval = preview.findChild<QMenu*>("slideshow_interval");
    QVERIFY(interval);
    QToolButton* interval_button = nullptr;
    for (auto* button : toolbar->findChildren<QToolButton*>())
    {
        if (button->menu() == interval) { interval_button = button; }
    }
    QVERIFY(interval_button && interval_button->isVisible());
    interval->popup(QPoint(50, 50));
    QVERIFY(interval->actions().size() < 15);
    for (auto* action : interval->actions())
    {
        if (action->text() == "5 秒") { action->trigger(); }
    }
    interval->hide();
    QCOMPARE(interval->title(), QString("播放设置"));
    QCOMPARE(interval_button->text(), "5 秒");
}

void correctness_test::shortcuts_open_table_data()
{
    QTest::addColumn<app_theme>("theme");
    QTest::addColumn<bool>("preview");
    for (bool preview : {false, true})
    {
        const char* window = preview ? "preview" : "gallery";
        QTest::addRow("%s-light", window) << app_theme::light << preview;
        QTest::addRow("%s-dark", window) << app_theme::dark << preview;
        QTest::addRow("%s-xp", window) << app_theme::xp << preview;
        QTest::addRow("%s-mac", window) << app_theme::mac << preview;
    }
}

void correctness_test::shortcuts_open_table()
{
    QFETCH(app_theme, theme);
    QFETCH(bool, preview);
    const auto restore = qScopeGuard([previous = current_theme()]() { apply_app_theme(previous); });
    std::unique_ptr<QMainWindow> owner;
    if (preview) { owner = std::make_unique<image_viewer_window>(); }
    else { owner = std::make_unique<main_window>(); }
    apply_app_theme(theme);
    auto* action = owner->findChild<QAction*>("show_shortcuts", Qt::FindDirectChildrenOnly);
    QVERIFY(action != nullptr);
    QCOMPARE(action->shortcuts(), QList<QKeySequence>{QKeySequence(Qt::Key_Question)});
    owner->setGeometry(70, 50, 660, 480);
    owner->show();
    bool table_seen = false;
    QTimer::singleShot(0, owner.get(), [&]()
    {
        auto* dialog = qobject_cast<QDialog*>(QApplication::activeModalWidget());
        QVERIFY(dialog != nullptr);
        const auto cleanup = qScopeGuard([dialog]() { dialog->reject(); });
        QVERIFY(dialog->windowFlags().testFlag(Qt::FramelessWindowHint));
        auto* title = dialog->findChild<QLabel*>("dialog_title");
        QVERIFY(title != nullptr);
        QCOMPARE(title->text(), QString("快捷键"));
        auto* close = dialog->findChild<QToolButton*>("window_close");
        QVERIFY(close != nullptr);
        QCOMPARE(close->mapTo(dialog, close->rect().center()).x() < dialog->width() / 2, theme == app_theme::mac);
        QVERIFY(!dialog->findChild<QToolButton*>("window_maximize"));
        QVERIFY(!dialog->findChild<QToolButton*>("window_minimize"));

        auto* table = dialog->findChild<QTableWidget*>();
        QVERIFY(table != nullptr);
        QCOMPARE(table->columnCount(), 2);
        QVERIFY(table->horizontalHeader()->isHidden());
        QCOMPARE(table->columnSpan(0, 0), 2);
        QCOMPARE(table->item(0, 0)->text(), preview ? QString("预览") : QString("图库"));
        QVERIFY(table->item(0, 0)->font().bold());
        QCOMPARE(table->alternatingRowColors(), theme == app_theme::mac);

        const auto contained = [&]()
        {
            const QRect bounds(owner->mapToGlobal(QPoint()), owner->size());
            return bounds.contains(dialog->frameGeometry());
        };
        QVERIFY(contained());
        dialog->move(-100, -100);
        QVERIFY(contained());
        dialog->resize(2000, 2000);
        QVERIFY(contained());
        owner->setGeometry(130, 80, 440, 360);
        QCoreApplication::processEvents();
        QVERIFY(contained());
        dialog->resize(320, 320);
        QCoreApplication::processEvents();
        QCOMPARE(table->horizontalScrollBar()->maximum(), 0);
        for (int row = 0; row < table->rowCount(); ++row)
        {
            if (table->columnSpan(row, 0) == 2) { continue; }
            const auto& action = table->item(row, 0)->text();
            if (table->fontMetrics().horizontalAdvance(action) > table->columnWidth(0) - 16)
            {
                QVERIFY2(table->rowHeight(row) >= table->fontMetrics().height() * 2 + 8, qPrintable(action));
            }
            const auto* cell = table->cellWidget(row, 1);
            QVERIFY(cell);
            QStringList keys;
            for (auto* label : cell->findChildren<QLabel*>())
            {
                keys.append(label->text());
                QVERIFY2(label->width() >= label->minimumSizeHint().width(), qPrintable(label->text()));
                QVERIFY2(cell->rect().contains(label->geometry()), qPrintable(label->text()));
            }
            QCOMPARE(keys.join(" / "), table->item(row, 1)->data(Qt::AccessibleTextRole).toString());
        }
        auto* bar = table->verticalScrollBar();
        QVERIFY(bar->maximum() > 0);
        QVERIFY(QTest::qWaitForWindowActive(dialog));
        QTest::keyClick(dialog, Qt::Key_End);
        QCOMPARE(bar->value(), bar->maximum());
        QTest::keyClick(dialog, Qt::Key_Home);
        QCOMPARE(bar->value(), 0);
        if (!preview) { QTest::keyClick(dialog, Qt::Key_Return); }
        else { QTest::mouseClick(close, Qt::LeftButton); }
        QVERIFY(!dialog->isVisible());
        table_seen = true;
    });
    action->trigger();
    QVERIFY(table_seen);
}

void correctness_test::card_focus_state()
{
    QGraphicsScene scene;
    scene.setSceneRect(0, 0, 400, 1200);
    auto* item = new waterfall_item();
    scene.addItem(item);
    layout_model model{QSize(200, 150), QRectF(0, 0, 200, 150)};
    item->bind_model(model, 0, "first.png", 200, 1);
    QVERIFY(item->flags().testFlag(QGraphicsItem::ItemIsFocusable));
    QGraphicsView view(&scene);
    view.resize(400, 300);
    view.show();
    view.activateWindow();
    QVERIFY(QTest::qWaitForWindowActive(&view));
    view.setFocus();
    scene.setFocus();
    item->setSelected(true);
    item->setFocus();
    QTRY_VERIFY(item->hasFocus());
    view.verticalScrollBar()->setValue(0);
    QTest::keyClick(&view, Qt::Key_Down);
    QVERIFY(view.verticalScrollBar()->value() > 0);
    QTest::keyClick(&view, Qt::Key_Up);
    QCOMPARE(view.verticalScrollBar()->value(), 0);
    const QImage focused = view.viewport()->grab().toImage();
    item->clearFocus();
    const QImage selected = view.viewport()->grab().toImage();
    QVERIFY(focused != selected);
    item->setFocus();
    item->reset();
    item->bind_model(model, 1, "second.png", 200, 2);
    QVERIFY(!item->hasFocus());
}

void correctness_test::scene_focus_tracks_path()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    view.resize(440, 400);
    view.show();
    scene.add_images({{"first.png", QSize(200, 150)}, {"second.png", QSize(200, 150)}});
    scene.layout_models(440);
    QTRY_COMPARE(scene.last_layout_index_, size_t(2));
    QVERIFY(scene.focus_path("first.png"));
    scene.active_items_[0]->setFocus();
    QCOMPARE(scene.focusItem(), static_cast<QGraphicsItem*>(scene.active_items_[0]));
    QVERIFY(scene.focus_path("second.png"));
    QCOMPARE(scene.focusItem(), static_cast<QGraphicsItem*>(scene.active_items_[1]));
}

void correctness_test::recent_menu_is_flat()
{
    QTemporaryDir dir;
    const QString image_path = dir.filePath("image.png");
    QImage image(100, 50, QImage::Format_RGB32);
    image.fill(Qt::blue);
    QVERIFY(image.save(image_path));
    QSettings settings("gyl30", "ImageViewer");
    settings.setValue("main_window/recent_folder_paths", QStringList{dir.path()});
    settings.setValue("main_window/recent_image_paths", QStringList{image_path});
    main_window window;
    window.show();
    QAction* recent = nullptr;
    for (auto* action : window.actions())
    {
        if (action->text() == "最近") { recent = action; }
    }
    QVERIFY(recent != nullptr);
    QStringList labels;
    QStringList paths;
    bool nested = false;
    QTimer::singleShot(0, &window, [&]()
    {
        auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
        if (menu == nullptr) { return; }
        for (auto* action : menu->actions())
        {
            labels.append(action->text());
            paths.append(action->data().toString());
            nested = nested || action->menu() != nullptr;
        }
        menu->close();
    });
    recent->trigger();
    QVERIFY(!nested);
    QCOMPARE(labels.size(), 2);
    QVERIFY(labels[0].contains(QFileInfo(dir.path()).fileName()));
    QVERIFY(labels[1].contains("image.png"));
    QVERIFY(!labels.join(' ').contains(dir.path()));
    QCOMPARE(paths, QStringList({dir.path(), image_path}));
}

void correctness_test::sorting_is_in_context_menu()
{
    main_window window;
    QVERIFY(!window.findChild<QToolButton*>("more_menu"));
    QVERIFY(window.findChild<QToolButton*>("sort_options") == nullptr);
    auto* scene = window.findChild<waterfall_scene*>();
    QSignalSpy sort_requested(scene, &waterfall_scene::request_sort);
    QGraphicsSceneContextMenuEvent event(QEvent::GraphicsSceneContextMenu);
    event.setScenePos(QPointF(1, 1));
    event.setScreenPos(QPoint(40, 40));
    QTimer::singleShot(0, [&]()
    {
        auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
        QVERIFY(menu != nullptr);
        const auto actions = menu->actions();
        menu->close();
        QStringList top;
        for (auto* action : actions)
        {
            if (action->isSeparator()) { continue; }
            QVERIFY(!action->isShortcutVisibleInContextMenu());
            QVERIFY(!action->isIconVisibleInMenu());
            top.append(action->text());
        }
        QCOMPARE(top, QStringList({"打开", "最近", "排序", "主题", "清空缓存"}));
        auto* sort = window.findChild<QMenu*>("sort_menu");
        QVERIFY(sort && actions.contains(sort->menuAction()));
        QStringList labels;
        for (auto* action : sort->actions()) { labels.append(action->text()); }
        QVERIFY(labels.contains("文件名") && labels.contains("修改时间") && labels.contains("文件大小"));
    });
    scene->contextMenuEvent(&event);
    QCOMPARE(sort_requested.size(), 0);
}

void correctness_test::xcb_header_gestures()
{
    constexpr int kWindowOperationTimeoutMs = 15000;
    if (QGuiApplication::platformName() != "xcb" || QGuiApplication::screens().size() != 1)
    {
        QSKIP("系统拖动和缩放仅在单屏X11上验证");
    }
    QLibrary x11("libX11.so.6");
    QLibrary xtst("libXtst.so.6");
    if (!x11.load() || !xtst.load()) { QSKIP("需要系统X11/XTest测试库"); }
    const auto open = reinterpret_cast<void* (*)(const char*)>(x11.resolve("XOpenDisplay"));
    const auto close = reinterpret_cast<int (*)(void*)>(x11.resolve("XCloseDisplay"));
    const auto flush = reinterpret_cast<int (*)(void*)>(x11.resolve("XFlush"));
    const auto screen = reinterpret_cast<int (*)(void*)>(x11.resolve("XDefaultScreen"));
    const auto motion = reinterpret_cast<int (*)(void*, int, int, int, unsigned long)>(xtst.resolve("XTestFakeMotionEvent"));
    const auto button = reinterpret_cast<int (*)(void*, unsigned int, int, unsigned long)>(xtst.resolve("XTestFakeButtonEvent"));
    QVERIFY(open != nullptr && close != nullptr && flush != nullptr && screen != nullptr &&
            motion != nullptr && button != nullptr);
    void* display = open(nullptr);
    QVERIFY(display != nullptr);
    const QPoint saved_pointer = QCursor::pos();
    const auto cleanup = qScopeGuard([&]()
    {
        button(display, 1, false, 0);
        flush(display);
        close(display);
        QCursor::setPos(saved_pointer);
    });
    main_window window;
    window.setWindowState(Qt::WindowNoState);
    window.setGeometry(120, 80, 640, 360);
    window.show();
    window.raise();
    window.activateWindow();
    QVERIFY(QTest::qWaitForWindowExposed(&window));
    QVERIFY(QTest::qWaitForWindowActive(&window, kWindowOperationTimeoutMs));
    const qreal dpr = window.devicePixelRatioF();
    const QPoint delta(60, 40);
    const auto drag = [&](const QPoint& from)
    {
        const QRect initial = window.geometry();
        motion(display, screen(display), qRound(from.x() * dpr), qRound(from.y() * dpr), 0);
        flush(display);
        QTest::qWait(50);
        button(display, 1, true, 0);
        flush(display);
        QTest::qWait(100);
        for (int step = 1; step <= 10; ++step)
        {
            const QPoint point = from + delta * step / 10;
            motion(display, screen(display), qRound(point.x() * dpr), qRound(point.y() * dpr), 0);
            flush(display);
            QTest::qWait(50);
        }
        const bool responded = QTest::qWaitFor([&]() { return window.geometry() != initial; }, kWindowOperationTimeoutMs);
        button(display, 1, false, 0);
        flush(display);
        return responded;
    };
    auto* header = window.findChild<QWidget*>("window_title_bar");
    QVERIFY(header != nullptr);
    const QPoint before = window.pos();
    QVERIFY(drag(header->mapToGlobal(header->rect().center())));
    QTRY_VERIFY_WITH_TIMEOUT(window.x() > before.x() && window.y() > before.y(), kWindowOperationTimeoutMs);
    // 系统异步接管时可能少消费开头的位移；验证方向和逻辑像素上界。
    QVERIFY(window.x() - before.x() <= delta.x() + 3);
    QVERIFY(window.y() - before.y() <= delta.y() + 3);
    const QSize size = window.size();
    const QPoint corner = window.mapToGlobal(QPoint(window.width() - 2, window.height() - 2));
    auto* hit = QApplication::widgetAt(corner);
    qInfo() << "Resize target" << hit << "geometry" << window.geometry() << "DPR" << dpr;
    QVERIFY(drag(corner));
    qInfo() << "Resize result" << window.geometry() << "size delta" << window.size() - size;
    QTRY_VERIFY_WITH_TIMEOUT(window.width() > size.width() && window.height() > size.height(), kWindowOperationTimeoutMs);
    QVERIFY(window.width() - size.width() <= delta.x() + 3);
    QVERIFY(window.height() - size.height() <= delta.y() + 3);
    QCursor::setPos(window.findChild<waterfall_view*>()->viewport()->mapToGlobal(QPoint(40, 40)));
    QTest::qWait(50);
    QCOMPARE(window.cursor().shape(), Qt::ArrowCursor);
}

int main(int argc, char** argv)
{
#if defined(Q_OS_WIN) || defined(Q_OS_MACOS)
    QStandardPaths::setTestModeEnabled(true);
#endif
    QTemporaryDir settings_dir;
    qputenv("XDG_CONFIG_HOME", settings_dir.path().toUtf8());
    qputenv("XDG_CACHE_HOME", settings_dir.path().toUtf8());
    QImageReader::setAllocationLimit(kQtImageReaderAllocMB);
    QLocale::setDefault(QLocale(QLocale::English, QLocale::UnitedStates));
    QApplication app(argc, argv);
    app.setQuitOnLastWindowClosed(false);
    correctness_test test;
    return QTest::qExec(&test, argc, argv);
}

#include "correctness_test.moc"
