#include <QClipboard>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QGraphicsSceneContextMenuEvent>
#include <QMenu>
#include <QPainter>
#include <QScrollBar>
#include <QRandomGenerator>
#include "pool_blocker.h"
#include <QSignalSpy>
#include <QTextDocument>
#include <QTimer>
#include <algorithm>
#include <cmath>
#include <functional>
#include "file_scanner.h"
#include "test_main.h"
#include "waterfall_item.h"
#include "waterfall_scene.h"
#include "waterfall_view.h"

namespace
{
using card_map = QMap<QString, waterfall_item*>;
using geometry_map = QMap<QString, QRectF>;

QString image_path(int index) { return QString("/nope/%1.png").arg(index); }

QList<image_meta> make_images(int first, int count)
{
    QList<image_meta> images;
    for (int i = first; i < first + count; ++i)
    {
        images.append({image_path(i), QSize(400, 200 + i % 7 * 100)});
    }
    return images;
}

card_map visible_cards(const waterfall_scene& scene)
{
    card_map cards;
    for (auto* item : scene.items())
    {
        auto* card = dynamic_cast<waterfall_item*>(item);
        if (card != nullptr && card->isVisible())
        {
            cards.insert(card->get_path(), card);
        }
    }
    return cards;
}

geometry_map visible_geometry(const waterfall_scene& scene)
{
    geometry_map geometry;
    const card_map cards = visible_cards(scene);
    for (auto it = cards.cbegin(); it != cards.cend(); ++it)
    {
        geometry.insert(it.key(), it.value()->mapRectToScene(it.value()->boundingRect()).toAlignedRect());
    }
    return geometry;
}

// 从零加载同一批图片时的布局，作为增量操作的对照。
geometry_map fresh_geometry(const QList<image_meta>& images, int width, const QSize& view_size)
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(view_size);
    view.show();
    scene.add_images(images);
    scene.layout_models(width);
    if (!QTest::qWaitFor([&]() { return qRound(scene.sceneRect().width()) == width; }))
    {
        return {};
    }
    return visible_geometry(scene);
}

QList<load_task> all_tasks(const QSignalSpy& requests)
{
    QList<load_task> tasks;
    for (const auto& arguments : requests)
    {
        tasks += qvariant_cast<QList<load_task>>(arguments.first());
    }
    return tasks;
}

void finish_task(waterfall_scene& scene, const load_task& task, const QSize& size, const QColor& color = Qt::red)
{
    QImage image(size, QImage::Format_RGB32);
    image.fill(color);
    scene.on_image_loaded(task.id, task.path, image, task.session_id);
}

QRectF visible_rect(const QGraphicsView& view)
{
    return view.mapToScene(view.viewport()->rect()).boundingRect();
}
}

class gallery_test : public QObject
{
    Q_OBJECT

   private slots:
    void scan_keeps_sizes_in_sorted_order();
    void scan_orders_duplicate_names_across_batches();
    void scroll_burst_loads_only_final_viewport();
    void context_menu_keeps_path_data();
    void context_menu_keeps_path();
    void content_near_viewport_height_is_stable();
    void widened_column_refreshes_thumbnail();
    void resize_corrects_foreign_layout();
    void scene_follows_width_within_same_columns();
    void extreme_tall_image_keeps_neighbors();
    void extreme_tall_image_shows_top();
    void tooltip_shows_literal_path();
    void arrows_select_adjacent_cards();
    void generated_navigation();
    void snapshot_focus();
    void generated_path_lookup();
    void tall_gallery_stays_reachable();
    void arrows_scroll_only_as_needed();
    void context_menu_marks_card();
    void widened_while_loading_refreshes_afterwards();
    void small_width_change_keeps_thumbnail();
    void refresh_does_not_loop_data();
    void refresh_does_not_loop();
    void remove_unknown_path();
    void remove_reflows_cards_data();
    void remove_reflows_cards();
    void remove_during_layout_data();
    void remove_during_layout();
    void remove_keeps_scroll_position_data();
    void remove_keeps_scroll_position();
    void remove_selected_image();
    void remove_focused_image_while_inactive();
    void remove_with_inflight_requests();
    void remove_during_scan();
    void remove_until_empty();
    void placement_is_independent_of_batches_data();
    void placement_is_independent_of_batches();
};

void gallery_test::scan_keeps_sizes_in_sorted_order()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    QList<image_meta> expected;
    for (int i = 0; i < 1013; ++i)
    {
        const auto path = directory.filePath(QString("photo%1.png").arg(i));
        if (i % 97 == 0)
        {
            QFile invalid(path);
            QVERIFY(invalid.open(QIODevice::WriteOnly));
            continue;
        }
        QImage image(1 + i % 19, 1 + i / 19, QImage::Format_RGB32);
        image.fill(Qt::blue);
        QVERIFY(image.save(path));
        expected.append({path, image.size()});
    }

    file_scanner scanner;
    QList<image_meta> actual;
    QSignalSpy finished(&scanner, &file_scanner::scan_finished);
    const int cancelled = scanner.stop_scan();
    connect(&scanner, &file_scanner::images_scanned_batch, this,
            [&](const QList<image_meta>& batch, int session)
    {
        if (session == cancelled)
        {
            QVERIFY(actual.isEmpty());
            scanner.stop_scan();
        }
        actual.append(batch);
    });
    scanner.start_scan(directory.path(), cancelled, 0, false);
    QVERIFY(finished.isEmpty());
    QVERIFY(!actual.isEmpty() && actual.size() < expected.size());
    for (qsizetype i = 0; i < actual.size(); ++i)
    {
        QCOMPARE(actual.at(i).path, expected.at(i).path);
    }
    actual.clear();
    scanner.start_scan(directory.path(), scanner.stop_scan(), 0, true);
    QCOMPARE(finished.size(), 1);
    QCOMPARE(finished.first().first().toInt(), expected.size());
    std::reverse(expected.begin(), expected.end());
    QCOMPARE(actual.size(), expected.size());
    for (qsizetype i = 0; i < expected.size(); ++i)
    {
        QCOMPARE(actual.at(i).path, expected.at(i).path);
        QCOMPARE(actual.at(i).original_size, expected.at(i).original_size);
    }
}

void gallery_test::scan_orders_duplicate_names_across_batches()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const QDir root(directory.path());
    QVERIFY(root.mkdir("A"));
    QVERIFY(root.mkdir("B"));
    QMap<int, QStringList> groups[3];
    for (int i = 0; i < 751; ++i)
    {
        const int size_group = i % 3;
        const int time_group = i % 5;
        QImage image(4 + 4 * size_group, 4, QImage::Format_RGB32);
        image.fill(Qt::blue);
        for (const QString& album : {QString("A"), QString("B")})
        {
            const auto path = root.filePath(QString("%1/photo%2.bmp").arg(album).arg(i));
            QVERIFY(image.save(path));
            QFile file(path);
            QVERIFY(file.open(QIODevice::ReadWrite));
            const auto timestamp = QDateTime::fromSecsSinceEpoch(1700000000 + time_group * 60);
            QVERIFY(file.setFileTime(timestamp, QFileDevice::FileModificationTime));
            groups[0][0].append(path);
            groups[1][time_group].append(path);
            groups[2][size_group].append(path);
        }
    }

    file_scanner scanner;
    QStringList actual;
    connect(&scanner, &file_scanner::images_scanned_batch, this, [&](const QList<image_meta>& batch)
    {
        for (const auto& image : batch) { actual.append(image.path); }
    });
    for (int mode = 0; mode < 3; ++mode)
    {
        QStringList expected;
        for (const auto& group : groups[mode]) { expected.append(group); }
        for (bool descending : {false, true})
        {
            actual.clear();
            if (descending) { std::reverse(expected.begin(), expected.end()); }
            scanner.start_scan(root.path(), scanner.stop_scan(), mode, descending);
            QCOMPARE(actual, expected);
        }
    }
}

void gallery_test::scroll_burst_loads_only_final_viewport()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    view.resize(500, 600);
    view.show();
    scene.add_images(make_images(0, 1000));
    scene.layout_models(view.viewport()->width());
    auto* bar = view.verticalScrollBar();
    QTRY_VERIFY(bar->maximum() > view.height());

    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    for (int step = 1; step <= 32; ++step)
    {
        bar->setValue(bar->maximum() * step / 32);
    }
    QTRY_COMPARE(requests.size(), 1);
    auto cards = visible_cards(scene);
    QVERIFY(!cards.isEmpty());
    for (const auto& task : all_tasks(requests))
    {
        auto* card = cards.take(task.path);
        QVERIFY(card != nullptr);
        QVERIFY(card->sceneBoundingRect().intersects(visible_rect(view)));
    }
    QVERIFY(cards.isEmpty());
}

void gallery_test::context_menu_keeps_path_data()
{
    QTest::addColumn<QString>("action_text");
    QTest::newRow("trash") << QString("移到回收站");
    QTest::newRow("reveal") << QString("定位文件");
    QTest::newRow("copy") << QString("复制路径");
}

void gallery_test::context_menu_keeps_path()
{
    QFETCH(QString, action_text);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    scene.add_images(make_images(0, 400));
    scene.layout_models(440);
    QTRY_VERIFY(visible_cards(scene).contains(image_path(0)));

    QString result;
    connect(&scene, &waterfall_scene::request_move_to_trash, &scene, [&](const QString& path) { result = path; });
    connect(&scene, &waterfall_scene::request_reveal_path, &scene, [&](const QString& path) { result = path; });
    QGuiApplication::clipboard()->clear();

    bool rebound = false;
    QTimer::singleShot(0, &scene, [&]()
    {
        auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
        if (menu == nullptr)
        {
            return;
        }
        scene.focus_path(image_path(300));
        rebound = !visible_cards(scene).contains(image_path(0));
        for (auto* action : menu->actions())
        {
            if (action->text() == action_text)
            {
                action->trigger();
            }
        }
        menu->close();
    });
    QGraphicsSceneContextMenuEvent event(QEvent::GraphicsSceneContextMenu);
    event.setScenePos(visible_cards(scene).value(image_path(0))->sceneBoundingRect().center());
    event.setScreenPos(QPoint(100, 100));
    QApplication::sendEvent(&scene, &event);

    QVERIFY(rebound);
    QCOMPARE(action_text == "复制路径" ? QGuiApplication::clipboard()->text() : result, image_path(0));
}

void gallery_test::content_near_viewport_height_is_stable()
{
    QList<image_meta> images;
    for (int i = 0; i < 8; ++i)
    {
        images.append({image_path(i), QSize(300, 500)});
    }
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    connect(&view, &waterfall_view::view_resized, &scene, &waterfall_scene::layout_models);

    const auto content_height = [&](int width)
    {
        waterfall_scene probe;
        probe.add_images(images);
        probe.layout_models(width);
        return QTest::qWaitFor([&]() { return qRound(probe.sceneRect().width()) == width; }) ?
            probe.sceneRect().height() : -1;
    };
    // 取“无滚动条放不下、有滚动条放得下”的高度，滚动条按需显示时没有稳定解。
    const int full_width = 1000;
    const qreal tall = content_height(full_width);
    const qreal low = content_height(full_width - view.verticalScrollBar()->sizeHint().width());
    QVERIFY(low > 0 && tall - low > 4);

    const int frame = 2 * view.frameWidth();
    view.resize(full_width + frame, qRound((tall + low) / 2) + frame);
    view.show();
    scene.add_images(images);
    scene.layout_models(view.viewport()->width());
    QTRY_VERIFY(!visible_cards(scene).isEmpty());
    QSignalSpy resized(&view, &waterfall_view::view_resized);
    // 覆盖多个 150 毫秒的重排周期；首次显示允许一次重排。
    QTest::qWait(900);
    QVERIFY2(resized.size() <= 1, qPrintable(QString("relayouts=%1").arg(resized.size())));
}

void gallery_test::resize_corrects_foreign_layout()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    connect(&view, &waterfall_view::view_resized, &scene, &waterfall_scene::layout_models);
    scene.add_images(make_images(0, 40));
    view.resize(900, 600);
    view.show();
    const auto fits = [&]() { return qRound(scene.sceneRect().width()) == view.viewport()->width(); };
    QTRY_VERIFY(fits());
    // 视口短暂变宽时场景按宽的布局，随后视口回到原宽度。
    view.resize(1500, 600);
    scene.layout_models(view.viewport()->width());
    QTRY_VERIFY(fits());
    view.resize(900, 600);
    QTRY_VERIFY(fits());
}

void gallery_test::scene_follows_width_within_same_columns()
{
    waterfall_scene scene;
    scene.add_images(make_images(0, 10));
    scene.layout_models(440);
    QTRY_COMPARE(scene.sceneRect().width(), 440.0);
    scene.layout_models(441);
    QTRY_COMPARE(scene.sceneRect().width(), 441.0);
}

void gallery_test::extreme_tall_image_keeps_neighbors()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    scene.add_images({{"tall", QSize(1, 100'000'000)}, {"b", QSize(100, 100)}, {"c", QSize(100, 100)}});
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), 3);
    const auto geometry = visible_geometry(scene);
    QCOMPARE(geometry["tall"].topLeft(), QPointF(10, 10));
    QCOMPARE(geometry["b"], QRectF(225, 10, 205, 205));
    QCOMPARE(geometry["c"], QRectF(225, 225, 205, 205));
    QVERIFY(scene.sceneRect().height() > geometry["c"].bottom());
}

void gallery_test::extreme_tall_image_shows_top()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"tall", QSize(2, 800)}});
    scene.layout_models(440);
    QTRY_COMPARE(requests.size(), 1);
    // 上半红、下半蓝。卡片只显示顶部，底边处仍应是红色。
    QImage image(2, 800, QImage::Format_RGB32);
    image.fill(Qt::blue);
    for (int y = 0; y < 400; ++y)
    {
        image.setPixelColor(0, y, Qt::red);
        image.setPixelColor(1, y, Qt::red);
    }
    const load_task task = all_tasks(requests).last();
    scene.on_image_loaded(task.id, task.path, image, task.session_id);

    const QRectF card = visible_geometry(scene).value("tall");
    QImage shown(20, 20, QImage::Format_RGB32);
    shown.fill(Qt::green);
    QPainter painter(&shown);
    scene.render(&painter, shown.rect(), QRectF(card.center().x(), card.bottom() - 60, 20, 20));
    painter.end();
    QCOMPARE(shown.pixelColor(10, 10), QColor(Qt::red));
}

void gallery_test::tooltip_shows_literal_path()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    const QStringList paths = {"/x/<b>bold</b>  a.png", "/x/plain & <1>.png"};
    scene.add_images({{paths[0], QSize(100, 100)}, {paths[1], QSize(100, 100)}});
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), 2);
    for (const QString& path : paths)
    {
        const QString tip = visible_cards(scene).value(path)->toolTip();
        QTextDocument document;
        document.setHtml(tip);
        const QString shown = Qt::mightBeRichText(tip) ? document.toPlainText().replace(QChar::Nbsp, ' ') : tip;
        QCOMPARE(shown, path);
    }
}

void gallery_test::generated_path_lookup()
{
    waterfall_scene scene;
    QRandomGenerator random(371);
    QStringList paths;
    const auto name = [](int i) { return QString("/相册/%1/%2.jpg").arg(i % 2 ? "A" : "a").arg(i / 2); };
    for (int step = 0; step < 10000; ++step)
    {
        const auto saved = scene.get_all_paths();
        QCOMPARE(saved, paths);
        if (step % 251 == 0)
        {
            scene.clear_items();
            paths.clear();
        }
        else if (random.bounded(4) == 0)
        {
            const auto path = name(random.bounded(32));
            const auto expected = paths.indexOf(path);
            const auto removed = scene.remove_image(path);
            QCOMPARE(removed.value_or(-1), expected);
            if (removed) { paths.removeAt(expected); }
        }
        else if (random.bounded(4) == 0)
        {
            QList<image_meta> batch;
            const auto count = random.bounded(8);
            for (int i = 0; i < count; ++i)
            {
                paths.append(name(random.bounded(32)));
                batch.append({paths.last(), QSize(40, 20)});
            }
            scene.add_images(batch);
        }
        const auto path = name(random.bounded(32));
        QCOMPARE(scene.index_of_path(path), paths.indexOf(path));
        const auto hint = random.bounded(-1, int(paths.size()) + 2);
        const auto index = scene.index_of_path(path, hint);
        if (paths.contains(path)) { QCOMPARE(paths.value(index), path); }
        else { QCOMPARE(index, -1); }
    }
}

void gallery_test::tall_gallery_stays_reachable()
{
    waterfall_scene scene;
    const image_meta tall{"tall", QSize(1, 100)};
    scene.add_images(QList<image_meta>(47720, tall));
    scene.layout_models(439);
    QTRY_COMPARE(scene.last_layout_index_, size_t(47720));
    scene.add_images(QList<image_meta>(4, tall));
    scene.layout_models(439);
    QTRY_COMPARE(scene.last_layout_index_, size_t(47724));
    for (int width : {439, 430, 440, 439, 649, 650})
    {
        if (width == 649)
        {
            // 两列也超限，穿插矮图让两列不等高。
            QList<image_meta> batch(90000, tall);
            for (int i = 0; i < batch.size(); i += 17) { batch[i].original_size = QSize(100, 1); }
            scene.add_images(batch);
        }
        scene.layout_models(width);
        QTRY_VERIFY(!scene.is_laying_out_);
        QCOMPARE(scene.last_layout_index_, scene.all_models_.size());
        QCOMPARE(scene.compact_layout_, width == 439 || width == 649);
        QHash<int, int> bottoms;
        for (const auto& model : scene.all_models_)
        {
            const auto& rect = model.layout_rect;
            auto& bottom = bottoms[int(rect.left())];
            QVERIFY(rect.top() >= bottom + kItemMargin);
            QVERIFY(rect.height() >= 1 && rect.bottom() <= scene.sceneRect().bottom());
            bottom = int(rect.bottom());
        }
    }
}

void gallery_test::snapshot_focus()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(1280, 800);
    view.show();
    const int count = qEnvironmentVariableIntValue("IV_SNAPSHOT_BENCH");
    const int n = count > 0 ? count : 128;
    auto photos = make_images(0, n);
    std::reverse(photos.begin(), photos.end());
    scene.add_images(photos);
    scene.layout_models(1260);
    QTRY_COMPARE(scene.last_layout_index_, size_t(n));
    if (count > 0)
    {
        const int steps = std::min(n, 512);
        const int start = (n - steps) / 2;
        QBENCHMARK
        {
            for (int i = start; i < start + steps; ++i)
            {
                QVERIFY(scene.focus_path(image_path(i), i));
                QCOMPARE(scene.selected_index(), n - 1 - i);
            }
        }
        return;
    }
    QRandomGenerator random(371);
    for (int i = 0; i < n; ++i)
    {
        for (int hint : {i, n - 1 - i, random.bounded(n), -1, n})
        {
            QVERIFY(scene.focus_path(image_path(i), hint));
            QCOMPARE(scene.selected_path(), image_path(i));
        }
    }
    QVERIFY(!scene.focus_path("missing", 0));
}

void gallery_test::generated_navigation()
{
    using D = waterfall_scene::direction;
    const int count = qEnvironmentVariableIntValue("IV_NAV_BENCH");
    if (count > 0)
    {
        waterfall_scene scene;
        QGraphicsView view(&scene);
        view.resize(1280, 800);
        view.show();
        scene.add_images(make_images(0, count));
        scene.layout_models(1260);
        QTRY_COMPARE(scene.last_layout_index_, size_t(count));
        QVERIFY(scene.select_nearby(count / 2));
        qint64 checksum = 0;
        QBENCHMARK
        {
            checksum = 0;
            scene.select_nearby(count / 2);
            QRandomGenerator random(371);
            for (int step = 0; step < 512; ++step)
            {
                scene.select_neighbor(static_cast<D>(random.bounded(4)));
                checksum += scene.selected_index();
            }
        }
        qInfo() << "cards" << count << "checksum" << checksum;
        return;
    }
    QRandomGenerator random(371);
    for (const int width : {1, 20, 21, 220, 439, 440, 655, 1259, 1260, 2400})
    {
        waterfall_scene scene;
        auto photos = make_images(0, random.bounded(64, 160));
        for (auto& photo : photos)
        {
            photo.original_size = QSize(random.bounded(1, 4097), random.bounded(1, 4097));
        }
        photos[1].original_size = QSize(1, 8192);
        photos[2].original_size = QSize(8192, 1);
        scene.add_images(photos.mid(0, 3));
        scene.layout_models(width);
        QTRY_COMPARE(scene.last_layout_index_, size_t(3));
        // 按原规则穷举全部候选，等距时选择原始序号最小的卡片。
        const auto check = [&]()
        {
            const int n = static_cast<int>(scene.last_layout_index_);
            for (int i = 0; i < n; ++i)
            {
                const auto& a = scene.all_models_[i].layout_rect;
                QVERIFY(a.width() >= 1 && a.height() >= 1 && a.height() <= kMaxCardAspect * a.width());
                if (i) { QVERIFY(scene.all_models_[i - 1].layout_rect.top() <= a.top()); }
                for (D key : {D::left, D::right, D::up, D::down})
                {
                    int target = -1;
                    std::pair<qreal, qreal> best;
                    for (int j = 0; j < n; ++j)
                    {
                        const auto& b = scene.all_models_[j].layout_rect;
                        const auto d = b.center() - a.center();
                        if (key == D::left && d.x() >= 0) { continue; }
                        if (key == D::right && d.x() <= 0) { continue; }
                        if (key == D::up && (d.x() || d.y() >= 0)) { continue; }
                        if (key == D::down && (d.x() || d.y() <= 0)) { continue; }
                        const auto rank = std::make_pair(std::abs(d.x()), std::abs(d.y()));
                        if (target < 0 || rank < best)
                        {
                            target = j;
                            best = rank;
                        }
                    }
                    QCOMPARE(scene.neighbor_index(i, key), target);
                }
            }
        };
        check();
        QVERIFY(scene.remove_image(photos[1].path));
        check();
        scene.add_images(photos.mid(3));
        scene.layout_models(width);
        QTRY_COMPARE(scene.last_layout_index_, size_t(photos.size() - 1));
        check();
    }
}

void gallery_test::arrows_select_adjacent_cards()
{
    using direction = waterfall_scene::direction;
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    // 两列：a、c 在左列，b、d 在右列。
    scene.add_images({{"a", QSize(100, 100)}, {"b", QSize(100, 110)}, {"c", QSize(100, 100)}, {"d", QSize(100, 100)}});
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), 4);
    const QList<std::pair<direction, QString>> steps = {
        {direction::down, "a"},  {direction::right, "b"}, {direction::down, "d"}, {direction::down, "d"},
        {direction::left, "c"},  {direction::up, "a"},    {direction::left, "a"}, {direction::last, "d"},
        {direction::first, "a"}};
    for (const auto& [towards, expected] : steps)
    {
        scene.select_neighbor(towards);
        QCOMPARE(scene.selected_path(), expected);
        QCOMPARE(scene.selectedItems().size(), 1);
    }
}

void gallery_test::arrows_scroll_only_as_needed()
{
    using direction = waterfall_scene::direction;
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 700);
    view.show();
    scene.add_images(make_images(0, 200));
    scene.layout_models(440);
    QTRY_VERIFY(visible_cards(scene).contains(image_path(0)));
    scene.select_neighbor(direction::down);
    QCOMPARE(scene.selected_path(), image_path(0));
    QCOMPARE(view.verticalScrollBar()->value(), 0);
    for (int i = 0; i < 20; ++i)
    {
        const QString previous = scene.selected_path();
        scene.select_neighbor(direction::down);
        QVERIFY(scene.selected_path() != previous);
        const QRectF card = visible_geometry(scene).value(scene.selected_path());
        QVERIFY2(visible_rect(view).contains(card), qPrintable(scene.selected_path()));
    }
    QVERIFY(view.verticalScrollBar()->value() > 0);
}

void gallery_test::context_menu_marks_card()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    scene.add_images({{"a", QSize(100, 100)}, {"b", QSize(100, 100)}});
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), 2);
    visible_cards(scene).value("a")->setSelected(true);
    QSignalSpy opened(&scene, &waterfall_scene::image_double_clicked);
    QString marked;
    QStringList commands;
    QTimer::singleShot(0, &scene, [&]()
    {
        auto* menu = qobject_cast<QMenu*>(QApplication::activePopupWidget());
        if (menu == nullptr)
        {
            return;
        }
        marked = scene.selected_path();
        for (auto* action : menu->actions())
        {
            if (!action->isSeparator()) { commands.append(action->text()); }
        }
        menu->actions().constFirst()->trigger();
        menu->close();
    });
    QGraphicsSceneContextMenuEvent event(QEvent::GraphicsSceneContextMenu);
    event.setScenePos(visible_cards(scene).value("b")->sceneBoundingRect().center());
    event.setScreenPos(QPoint(100, 100));
    QApplication::sendEvent(&scene, &event);
    QCOMPARE(commands, QStringList({"预览", "复制路径", "定位文件", "移到回收站"}));
    QCOMPARE(marked, QString("b"));
    QCOMPARE(opened.size(), 1);
    QCOMPARE(opened.first().first().toString(), QString("b"));
}

void gallery_test::widened_column_refreshes_thumbnail()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"photo.jpg", QSize(4000, 3000)}});
    scene.layout_models(440);
    QTRY_COMPARE(requests.size(), 1);
    const load_task first = all_tasks(requests).last();
    finish_task(scene, first, first.target_size, Qt::red);

    scene.layout_models(439);
    QTRY_COMPARE(requests.size(), 2);
    const load_task second = all_tasks(requests).last();
    auto* card = visible_cards(scene).value("photo.jpg");
    QCOMPARE(second.target_size.width(), qRound(card->sceneBoundingRect().width() * view.devicePixelRatioF()));
    QVERIFY(second.target_size.width() > first.target_size.width() * 3 / 2);
    QCOMPARE(card->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
    QCOMPARE(card->state(), waterfall_item::load_state::refreshing);

    finish_task(scene, second, second.target_size, Qt::blue);
    QCOMPARE(card->pixmap().toImage().pixelColor(0, 0), QColor(Qt::blue));
    QCOMPARE(card->pixmap().width(), second.target_size.width());
    QCOMPARE(requests.size(), 2);

    // 变回窄列时已有像素足够，再次变宽也无需重载。
    scene.layout_models(440);
    QTRY_COMPARE(qRound(scene.sceneRect().width()), 440);
    scene.layout_models(439);
    QTRY_COMPARE(qRound(scene.sceneRect().width()), 439);
    scene.update_viewport(visible_rect(view));
    QCOMPARE(requests.size(), 2);
}

void gallery_test::widened_while_loading_refreshes_afterwards()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images({{"photo.jpg", QSize(4000, 3000)}});
    scene.layout_models(440);
    QTRY_COMPARE(requests.size(), 1);
    const load_task first = all_tasks(requests).last();
    scene.layout_models(439);
    QTRY_COMPARE(qRound(scene.sceneRect().width()), 439);
    QCOMPARE(requests.size(), 1);
    finish_task(scene, first, first.target_size);
    QCOMPARE(requests.size(), 2);
    QVERIFY(all_tasks(requests).last().target_size.width() > first.target_size.width());
}

void gallery_test::small_width_change_keeps_thumbnail()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(700, 600);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    scene.add_images(make_images(0, 6));
    scene.layout_models(620);
    QTRY_VERIFY(!requests.isEmpty());
    for (const load_task& task : all_tasks(requests))
    {
        finish_task(scene, task, task.target_size);
    }
    const qsizetype initial = all_tasks(requests).size();
    scene.layout_models(640);
    QTRY_COMPARE(qRound(scene.sceneRect().width()), 640);
    scene.update_viewport(visible_rect(view));
    QCOMPARE(all_tasks(requests).size(), initial);
}

void gallery_test::refresh_does_not_loop_data()
{
    QTest::addColumn<QSize>("original");
    QTest::addColumn<QString>("result");
    QTest::addColumn<int>("expected");
    QTest::newRow("small-original") << QSize(100, 75) << QString("original") << 1;
    QTest::newRow("first-decode-fails") << QSize(4000, 3000) << QString("fail") << 1;
    QTest::newRow("refresh-fails") << QSize(4000, 3000) << QString("refresh-fail") << 2;
    QTest::newRow("rounded-narrower") << QSize(4000, 3000) << QString("rounded") << 2;
    QTest::newRow("decoder-returns-less") << QSize(4000, 3000) << QString("less") << 2;
}

void gallery_test::refresh_does_not_loop()
{
    QFETCH(QSize, original);
    QFETCH(QString, result);
    QFETCH(int, expected);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    qsizetype answered = 0;
    const auto answer = [&]()
    {
        // 上限只用于让失控的循环以失败告终。
        for (int round = 0; round < 10 && answered < all_tasks(requests).size(); ++round)
        {
            const load_task task = all_tasks(requests).at(answered++);
            QSize size = task.target_size;
            if (result == "fail" || (result == "refresh-fail" && answered > 1))
            {
                scene.on_image_loaded(task.id, task.path, QImage(), task.session_id);
                continue;
            }
            if (result == "original")
            {
                size = original;
            }
            else if (result == "rounded")
            {
                size -= QSize(1, 1);
            }
            else if (result == "less")
            {
                size /= 4;
            }
            finish_task(scene, task, size);
        }
    };
    scene.add_images({{"photo.jpg", original}});
    scene.layout_models(440);
    QTRY_COMPARE(requests.size(), 1);
    answer();
    scene.layout_models(439);
    QTRY_COMPARE(qRound(scene.sceneRect().width()), 439);
    for (int i = 0; i < 3; ++i)
    {
        answer();
        scene.update_viewport(visible_rect(view));
    }
    QCOMPARE(all_tasks(requests).size(), expected);
    if (result == "refresh-fail")
    {
        auto* card = visible_cards(scene).value("photo.jpg");
        QCOMPARE(card->state(), waterfall_item::load_state::ready);
        QCOMPARE(card->pixmap().toImage().pixelColor(0, 0), QColor(Qt::red));
    }
}

void gallery_test::remove_unknown_path()
{
    waterfall_scene scene;
    QVERIFY(!scene.remove_image(image_path(0)));
    scene.add_images(make_images(0, 3));
    QVERIFY(!scene.remove_image("/nope/missing.png"));
    QCOMPARE(scene.get_all_paths().size(), 3);
    // 尚未布局时也能移除。
    QVERIFY(scene.remove_image(image_path(1)));
    QCOMPARE(scene.get_all_paths(), QStringList({image_path(0), image_path(2)}));
}

void gallery_test::remove_reflows_cards_data()
{
    QTest::addColumn<int>("index");
    QTest::newRow("first") << 0;
    QTest::newRow("middle") << 4;
    QTest::newRow("last") << 9;
}

void gallery_test::remove_reflows_cards()
{
    QFETCH(int, index);
    const QSize view_size(500, 3000);
    QList<image_meta> images = make_images(0, 10);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(view_size);
    view.show();
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), images.size());

    QVERIFY(scene.remove_image(images[index].path));
    QVERIFY(!visible_cards(scene).contains(images[index].path));
    QVERIFY(!scene.get_all_paths().contains(images[index].path));
    images.removeAt(index);
    const geometry_map expected = fresh_geometry(images, 440, view_size);
    QCOMPARE(expected.size(), images.size());
    QTRY_COMPARE(visible_geometry(scene), expected);
}

void gallery_test::remove_during_layout_data()
{
    QTest::addColumn<bool>("laid_out");
    QTest::newRow("first-layout") << false;
    QTest::newRow("resize") << true;
}

void gallery_test::remove_during_layout()
{
    QFETCH(bool, laid_out);
    const QSize view_size(700, 3000);
    QList<image_meta> images = make_images(0, 12);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(view_size);
    view.show();
    scene.add_images(images);
    if (laid_out)
    {
        scene.layout_models(440);
        QTRY_COMPARE(visible_cards(scene).size(), images.size());
    }

    pool_blocker blocker;
    scene.layout_models(640);
    for (int index : {7, 2})
    {
        QVERIFY(scene.remove_image(images[index].path));
        images.removeAt(index);
    }
    blocker.unblock();
    const geometry_map expected = fresh_geometry(images, 640, view_size);
    QCOMPARE(expected.size(), images.size());
    QTRY_COMPARE(visible_geometry(scene), expected);
}

void gallery_test::remove_keeps_scroll_position_data()
{
    QTest::addColumn<int>("index");
    QTest::newRow("above-viewport") << 10;
    QTest::newRow("in-viewport") << 1000;
    QTest::newRow("below-viewport") << 1900;
}

void gallery_test::remove_keeps_scroll_position()
{
    QFETCH(int, index);
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    connect(&view, &waterfall_view::view_resized, &scene, &waterfall_scene::layout_models);
    view.resize(800, 600);
    view.show();
    QSignalSpy resized(&view, &waterfall_view::view_resized);
    QTRY_VERIFY(!resized.isEmpty());
    scene.add_images(make_images(0, 2000));
    scene.layout_models(view.viewport()->width());
    QTRY_COMPARE(qRound(scene.sceneRect().width()), view.viewport()->width());
    QVERIFY(scene.focus_path(image_path(1000)));
    scene.clearSelection();

    const auto offsets = [&]()
    {
        QMap<QString, qreal> result;
        const card_map cards = visible_cards(scene);
        for (auto it = cards.cbegin(); it != cards.cend(); ++it)
        {
            result.insert(it.key(), it.value()->sceneBoundingRect().center().y() - visible_rect(view).center().y());
        }
        return result;
    };
    const int scroll = view.verticalScrollBar()->value();
    QVERIFY(scroll > 10 * view.viewport()->height());
    QMap<QString, qreal> before = offsets();
    before.remove(image_path(index));

    QSignalSpy relayouts(&scene, &QGraphicsScene::sceneRectChanged);
    QVERIFY(scene.remove_image(image_path(index)));
    QTRY_VERIFY(!relayouts.isEmpty());
    QVERIFY(std::abs(view.verticalScrollBar()->value() - scroll) < view.viewport()->height());
    // 视口中央附近仍是同一张图。
    const auto nearest = std::min_element(before.cbegin(), before.cend(),
                                          [](qreal left, qreal right) { return std::abs(left) < std::abs(right); });
    const QMap<QString, qreal> after = offsets();
    QVERIFY(after.contains(nearest.key()));
    QVERIFY(std::abs(after.value(nearest.key()) - nearest.value()) < view.viewport()->height() / 4.0);
}

void gallery_test::remove_selected_image()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    scene.add_images(make_images(0, 6));
    scene.layout_models(440);
    QTRY_VERIFY(visible_cards(scene).contains(image_path(1)));
    QVERIFY(scene.focus_path(image_path(1)));
    QCOMPARE(scene.selectedItems().size(), 1);

    QSignalSpy selection(&scene, &QGraphicsScene::selectionChanged);
    QVERIFY(scene.remove_image(image_path(1)));
    QVERIFY(scene.selectedItems().isEmpty());
    QVERIFY(!selection.isEmpty());
    QVERIFY(scene.focusItem() == nullptr);
    QTRY_VERIFY(visible_cards(scene).contains(image_path(2)));
    QVERIFY(scene.focus_path(image_path(2)));
    QCOMPARE(dynamic_cast<waterfall_item*>(scene.selectedItems().value(0))->get_path(), image_path(2));
}

void gallery_test::remove_focused_image_while_inactive()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 600);
    view.show();
    view.activateWindow();
    view.setFocus();
    scene.add_images(make_images(0, 60));
    scene.layout_models(440);
    QTRY_VERIFY(visible_cards(scene).contains(image_path(1)));
    QTRY_VERIFY(scene.isActive());
    QVERIFY(scene.focus_path(image_path(1)));
    QVERIFY(scene.focusItem() != nullptr);

    // 在预览窗口中删除图片时，图库窗口处于未激活状态。
    QWidget preview;
    preview.show();
    preview.activateWindow();
    QTRY_VERIFY(!scene.isActive());
    const qsizetype card_count = visible_cards(scene).size();
    QVERIFY(scene.remove_image(image_path(1)));
    QVERIFY(!visible_cards(scene).contains(image_path(1)));
    // 回收的卡片重新用于其他图片。
    QTRY_VERIFY(visible_cards(scene).size() >= card_count);

    preview.close();
    view.activateWindow();
    QTRY_VERIFY(scene.isActive());
    QVERIFY(scene.focusItem() == nullptr);
}

void gallery_test::remove_with_inflight_requests()
{
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 3000);
    view.show();
    QSignalSpy requests(&scene, &waterfall_scene::request_load_batch);
    QSignalSpy cancelled(&scene, &waterfall_scene::request_cancel_batch);
    scene.add_images(make_images(0, 4));
    scene.layout_models(440);
    QTRY_COMPARE(all_tasks(requests).size(), 4);
    const QList<load_task> tasks = all_tasks(requests);

    QVERIFY(scene.remove_image(image_path(1)));
    QCOMPARE(cancelled.size(), 1);
    QCOMPARE(qvariant_cast<QList<QString>>(cancelled.first().first()), QList<QString>{image_path(1)});
    const QMap<QString, QColor> colors{{image_path(0), Qt::red}, {image_path(1), Qt::black},
                                       {image_path(2), Qt::green}, {image_path(3), Qt::blue}};
    for (const load_task& task : tasks)
    {
        finish_task(scene, task, task.target_size, colors.value(task.path));
    }
    const card_map cards = visible_cards(scene);
    QCOMPARE(cards.keys(), QStringList({image_path(0), image_path(2), image_path(3)}));
    for (auto it = cards.cbegin(); it != cards.cend(); ++it)
    {
        QCOMPARE(it.value()->pixmap().toImage().pixelColor(0, 0), colors.value(it.key()));
    }
}

void gallery_test::remove_during_scan()
{
    const QSize view_size(500, 4000);
    QList<image_meta> images = make_images(0, 6);
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(view_size);
    view.show();
    scene.add_images(images);
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).size(), images.size());

    QVERIFY(scene.remove_image(image_path(2)));
    images.removeAt(2);
    scene.add_images(make_images(6, 6));
    images += make_images(6, 6);
    scene.layout_models(440);
    QCOMPARE(scene.get_all_paths().size(), images.size());
    const geometry_map expected = fresh_geometry(images, 440, view_size);
    QCOMPARE(expected.size(), images.size());
    QTRY_COMPARE(visible_geometry(scene), expected);
}

void gallery_test::remove_until_empty()
{
    waterfall_scene scene;
    waterfall_view view;
    view.setScene(&scene);
    view.resize(500, 300);
    view.show();
    scene.add_images(make_images(0, 6));
    scene.layout_models(440);
    QTRY_VERIFY(view.verticalScrollBar()->maximum() > 0);
    for (int i = 0; i < 6; ++i)
    {
        QVERIFY(scene.remove_image(image_path(i)));
    }
    QVERIFY(scene.get_all_paths().isEmpty());
    QVERIFY(visible_cards(scene).isEmpty());
    QTRY_COMPARE(view.verticalScrollBar()->maximum(), 0);

    scene.add_images(make_images(6, 1));
    scene.layout_models(440);
    QTRY_COMPARE(visible_cards(scene).keys(), QStringList{image_path(6)});
    QCOMPARE(visible_geometry(scene).first().topLeft(), QPointF(kItemMargin, kItemMargin));
}

void gallery_test::placement_is_independent_of_batches_data()
{
    QTest::addColumn<bool>("incremental");
    QTest::newRow("single-batch") << false;
    QTest::newRow("image-by-image") << true;
}

void gallery_test::placement_is_independent_of_batches()
{
    QFETCH(bool, incremental);
    const QList<image_meta> images{{"a", QSize(100, 100)}, {"b", QSize(100, 200)}, {"c", QSize()},
                                   {"d", QSize(1000, 1)}, {"e", QSize(100, 50)}, {"f", QSize(100, 100)}};
    waterfall_scene scene;
    QGraphicsView view(&scene);
    view.resize(500, 1000);
    view.show();
    if (incremental)
    {
        for (const image_meta& image : images)
        {
            scene.add_images({image});
            scene.layout_models(440);
            QTRY_VERIFY(visible_cards(scene).contains(image.path));
        }
    }
    else
    {
        scene.add_images(images);
        scene.layout_models(440);
        QTRY_COMPARE(visible_cards(scene).size(), images.size());
    }
    const geometry_map expected{{"a", QRectF(10, 10, 205, 205)}, {"b", QRectF(225, 10, 205, 410)},
                                {"c", QRectF(10, 225, 205, 205)}, {"d", QRectF(225, 430, 205, 1)},
                                {"e", QRectF(10, 440, 205, 102)}, {"f", QRectF(225, 441, 205, 205)}};
    QCOMPARE(visible_geometry(scene), expected);
    QCOMPARE(scene.sceneRect(), QRectF(0, 0, 440, 706));
}

int main(int argc, char** argv) { return run_isolated_test<gallery_test>(argc, argv); }

#include "gallery_test.moc"
