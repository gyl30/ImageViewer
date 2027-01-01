#include "image_decode.h"
#include "image_loader.h"
#include "image_pipeline.h"
#include "jpeg_spectral.h"
#include "jpeg_tiles_item.h"
#include "jpeg_scan.h"
#include <QColorSpace>
#include <QImageReader>
#include <QPainter>
#include <QStyleOptionGraphicsItem>
#include <QTemporaryDir>
#include <QtTest>
#include <cstdio>
#include <cstdlib>
#include <jpeglib.h>

namespace
{
enum class encoding { spectral, extended, restart, sequential };

QByteArray make_jpeg(QSize size, int sampling, encoding mode = encoding::spectral)
{
    jpeg_compress_struct c{};
    jpeg_error_mgr error{};
    c.err = jpeg_std_error(&error);
    jpeg_create_compress(&c);
    unsigned char* data = nullptr;
    unsigned long length = 0;
    jpeg_mem_dest(&c, &data, &length);
    c.image_width = size.width();
    c.image_height = size.height();
    c.input_components = 3;
    c.in_color_space = JCS_RGB;
    jpeg_set_defaults(&c);
    c.comp_info[0].h_samp_factor = c.comp_info[0].v_samp_factor = sampling;
    const jpeg_scan_info scans[] = {
        {3, {0, 1, 2}, 0, 0, 0, 0},
        {1, {1}, 1, 5, 0, 0}, {1, {2}, 1, 5, 0, 0}, {1, {0}, 1, 5, 0, 0},
        {1, {1}, 6, 63, 0, 0}, {1, {2}, 6, 63, 0, 0}, {1, {0}, 6, 63, 0, 0},
    };
    const jpeg_scan_info extended[] = {
        scans[0], scans[1], scans[2], scans[3],
        {1, {1}, 6, 25, 0, 0}, {1, {2}, 6, 25, 0, 0}, {1, {0}, 6, 25, 0, 0},
        {1, {1}, 26, 63, 0, 0}, {1, {2}, 26, 63, 0, 0}, {1, {0}, 26, 63, 0, 0},
    };
    if (mode == encoding::restart) { c.restart_in_rows = 1; }
    else if (mode != encoding::sequential)
    {
        c.scan_info = mode == encoding::extended ? extended : scans;
        c.num_scans = mode == encoding::extended ? 10 : 7;
    }
    jpeg_start_compress(&c, TRUE);
    const auto profile = QColorSpace(QColorSpace::SRgb).iccProfile();
    jpeg_write_icc_profile(&c, reinterpret_cast<const uchar*>(profile.constData()), profile.size());
    QByteArray line(3 * size.width(), Qt::Uninitialized);
    for (int y = 0; y < size.height(); ++y)
    {
        if (mode == encoding::sequential) { line.fill(char(y / 256)); }
        else
        {
            for (int i = 0; i < line.size(); ++i) { line[i] = char((i * 73 + y * 19 + i * y / 13) % 256); }
        }
        auto* row = reinterpret_cast<uchar*>(line.data());
        jpeg_write_scanlines(&c, &row, 1);
    }
    jpeg_finish_compress(&c);
    jpeg_destroy_compress(&c);
    const QByteArray result(reinterpret_cast<char*>(data), length);
    std::free(data);
    return result;
}
}

class spectral_test : public QObject
{
    Q_OBJECT

   private slots:
    void tall_sequential_preview_preserves_source_size()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("long.jpg");
        const QSize size(1200, 56000);
        QFile file(path);
        QVERIFY(file.open(QIODevice::WriteOnly));
        const auto data = make_jpeg(size, 2, encoding::sequential);
        QCOMPARE(file.write(data), data.size());
        file.close();

        image_pipeline pipeline;
        for (auto budget : {0, 64 * 1024 * 1024})
        {
            preview_result result(path);
            result.decode({1024, 768}, budget, [] { return false; }, {1024, 768}, &pipeline);
            QVERIFY2(result.error.isEmpty(), qPrintable(result.error));
            QCOMPARE(result.original_size, size);
            QVERIFY(result.tile_source.has_value());
            QCOMPARE(result.image.size(), QSize(150, 7000));
        }
    }

    void prefetch_accounts_for_coefficient_planes()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("prefetch.jpg");
        const QSize size(257, 513);
        for (auto mode : {encoding::spectral, encoding::restart})
        {
            QFile file(path);
            QVERIFY(file.open(QIODevice::WriteOnly));
            const auto data = make_jpeg(size, 1, mode);
            QCOMPARE(file.write(data), data.size());
            file.close();
            const auto budget = size.width() * size.height() * 4;
            QVERIFY(data.size() < budget);
            const auto [image, error] = load_image_file(path, budget);
            QVERIFY(error.isEmpty());
            QCOMPARE(image.isNull(), mode == encoding::spectral);
            QCOMPARE(load_image_file(path, 0).first.size(), size);
        }
    }

    void prefetch_reads_only_bounded_overviews()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("next.jpg");
        const QSize size(719, 9217);
        const QSize target(size.width() / 8, size.height() / 8);
        constexpr qsizetype budget = 16 * 1024 * 1024;
        for (auto mode : {encoding::spectral, encoding::extended})
        {
            const auto data = make_jpeg(size, 1, mode);
            QVERIFY(data.size() < budget);
            QFile file(path);
            QVERIFY(file.open(QIODevice::WriteOnly));
            QCOMPARE(file.write(data), data.size());
            file.close();
            image_pipeline pipeline;
            preview_result next(path);
            next.decode(target, budget, [] { return false; }, target, &pipeline);
            if (mode == encoding::spectral)
            {
                QImageReader reference(path);
                reference.setScaledSize(target);
                QCOMPARE(next.image, reference.read());
                QVERIFY(next.tile_source.has_value());
                QVERIFY(!next.tile_source->scan_ends.isEmpty());
            }
            else { QVERIFY(next.image.isNull()); }

            preview_result full(path);
            full.decode({}, budget, [] { return false; }, target, &pipeline);
            QVERIFY(full.image.isNull());
            QCOMPARE(pipeline.retained_bytes(), 0);
        }
    }

    void prepared_selection_respects_file_version()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("selected.jpg");
        const QSize size(719, 9217);
        const QSize target(size.width() / 8, size.height() / 8);
        image_pipeline pipeline;
        for (auto mode : {encoding::spectral, encoding::extended})
        {
            const auto data = make_jpeg(size, 1, mode);
            QFile file(path);
            QVERIFY(file.open(QIODevice::WriteOnly));
            QCOMPARE(file.write(data), data.size());
            file.close();
            if (mode == encoding::spectral)
            {
                pipeline.prepare_selection(path, [] { return true; });
                QCOMPARE(pipeline.retained_bytes(), 0);
                pipeline.prepare_selection(path, [] { return false; });
                QCOMPARE(pipeline.retained_bytes(), target.width() * target.height() * 4);
            }
            QImageReader reference(path);
            reference.setScaledSize(target);
            preview_result result(path);
            result.decode(target, 0, [] { return false; }, target, &pipeline);
            QCOMPARE(result.image, reference.read());
            QCOMPARE(result.tile_source.has_value(), mode == encoding::spectral);
            if (mode == encoding::spectral)
            {
                QCOMPARE(pipeline.retained_bytes(), 0);
                pipeline.prepare_selection(path, [] { return false; });
            }
        }
        pipeline.clear();
        QCOMPARE(pipeline.retained_bytes(), 0);
    }

    void preview_matches_qt_at_native_and_reduced_sizes()
    {
        QTemporaryDir dir;
        const QSize size(719, 9217);
        for (const auto [sampling, mode] : {std::pair{1, encoding::spectral}, {2, encoding::spectral}, {1, encoding::extended}})
        {
            const auto path = dir.filePath("preview.jpg");
            QFile out(path);
            QVERIFY(out.open(QIODevice::WriteOnly));
            const auto data = make_jpeg(size, sampling, mode);
            QCOMPARE(out.write(data), data.size());
            out.close();
            image_pipeline pipeline;
            for (int scale : {8, 4, 2, 1})
            {
                const QSize target(size.width() / scale, size.height() / scale);
                QImageReader reader(path);
                reader.setScaledSize(target);
                const auto reference = reader.read();
                QVERIFY(!reference.isNull());
                preview_result result(path);
                result.decode(target, 0, [] { return false; }, target, &pipeline);
                QCOMPARE(result.tile_source.has_value(), mode == encoding::spectral && scale != 1);
                QCOMPARE(result.image, reference);
                QCOMPARE(result.image.colorSpace(), reference.colorSpace());
                QCOMPARE(result.source_size, size);
            }
        }
    }

    void preview_tiles_match_full_image_after_jump_and_backtrack_data()
    {
        QTest::addColumn<int>("sampling");
        QTest::newRow("444") << 1;
        QTest::newRow("420") << 2;
    }

    void preview_tiles_match_full_image_after_jump_and_backtrack()
    {
        QFETCH(int, sampling);
        QTemporaryDir dir;
        const auto path = dir.filePath("tiles.jpg");
        const QSize size(719, 9217);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        const auto bytes = make_jpeg(size, sampling);
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();
        image_pipeline pipeline;
        preview_result result(path);
        result.decode({800, 600}, 0, [] { return false; }, {800, 600}, &pipeline);
        QVERIFY(result.tile_source);
        QCOMPARE(result.tile_source->scan_ends.size(), 7);
        pipeline.clear();
        jpeg_tiles_item item(path, result.version, size, *result.tile_source);
        const auto full = QImageReader(path).read();
        QVERIFY(!full.isNull());
        for (int y : {4096, 4700, 8617, 0})
        {
            const QRect area(0, y, size.width(), 600);
            QVERIFY(item.show_region(area, 1));
            QTRY_VERIFY(item.is_complete());
            QVERIFY(item.tile_bytes() < full.sizeInBytes());
            QImage actual(area.size(), QImage::Format_RGB32);
            actual.setColorSpace(full.colorSpace());
            QPainter painter(&actual);
            painter.translate(0, -y);
            QStyleOptionGraphicsItem option;
            option.exposedRect = area;
            item.paint(&painter, &option, nullptr);
            painter.end();
            QCOMPARE(actual, full.copy(area));
        }
    }

    void fallback_delivers_once()
    {
        QTemporaryDir dir;
        qputenv("XDG_CACHE_HOME", dir.path().toUtf8());
        const auto path = dir.filePath("extended.jpg");
        const QSize size(512, 12288);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        const auto bytes = make_jpeg(size, 2, encoding::extended);
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();
        const load_task task{42, path, size / 2, 1, size, {0, 6144, 512, 2048}};
        QImageReader reader(path);
        reader.setScaledSize(task.target_size);
        const auto expected = reader.read().copy(0, 3072, 256, 1024);
        QVERIFY(!expected.isNull());
        image_loader loader;
        QSignalSpy starts(&loader, &image_loader::thumbnail_started);
        QSignalSpy previews(&loader, &image_loader::thumbnail_preview);
        QSignalSpy loaded(&loader, &image_loader::thumbnail_loaded);
        loader.request_thumbnails({task});
        QTRY_COMPARE(loaded.size(), 1);
        QCOMPARE(starts.size(), 1);
        QVERIFY(previews.isEmpty());
        QCOMPARE(loaded.first().at(2).value<QImage>(), expected);
    }

    void interrupted_preview()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("overview.jpg");
        const QSize size(264, 3608);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        const auto bytes = make_jpeg(size, 2);
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();
        bool cancel = false;
        image_file file(path, [&]() { return cancel; });
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto layout = read_jpeg_layout(file);
        const auto version = image_version::read(path);
        jpeg_spectral_cache cache;
        load_task task{1, path, size / 2, 1, size, {0, 2304, 264, 640}};
        QImage first;
        QVERIFY(cache.read(file, task, version, layout.spectral_scan, [&](const QImage& image)
        {
            first = image;
            cancel = true;
        }).isNull());
        QVERIFY(!first.isNull());
        QVERIFY(cache.bytes() >= first.sizeInBytes());
        cancel = false;
        task.clip.adjust(0, 64, 0, -64);
        task.target_size = size / 4;
        QImage second;
        const auto result = cache.read(file, task, version, layout.spectral_scan, [&](const QImage& image) { second = image; });
        QCOMPARE(second, first.copy(0, 8, first.width(), 64));
        QImageReader reference(path);
        reference.setScaledSize(size / 4);
        QCOMPARE(result, reference.read().copy(0, task.clip.top() / 4, 66, 128));
        cache.clear();
        QCOMPARE(cache.bytes(), 0);
    }

    void cached_rows()
    {
        jpeg_rows cache;
        load_task task{1, "rows.jpg", {129, 1000}, 1, {517, 4007}, {}};
        image_version version{1024, 1, 0};
        QList<QRect> decoded;
        const auto read = [&](int y, int h)
        {
            task.clip = {0, y, 517, h};
            return cache.read(task, version, [&](const load_task& part)
            {
                decoded.append(part.clip);
                const int d = jpeg_divisor(517, part.target_size.width());
                QImage image((517 + d - 1) / d, (part.clip.height() + d - 1) / d, QImage::Format_RGB32);
                image.setColorSpace(QColorSpace::SRgb);
                for (int i = 0; i < image.height(); ++i)
                {
                    std::fill_n(reinterpret_cast<QRgb*>(image.scanLine(i)), image.width(),
                                0xff000000u + unsigned(i + part.clip.top() / d));
                }
                return image;
            });
        };
        QVERIFY(!read(0, 1024).isNull());
        QVERIFY(!read(2048, 1959).isNull());
        decoded.clear();
        const auto image = read(512, 3495);
        QCOMPARE(decoded, QList<QRect>({QRect(0, 1024, 517, 1024)}));
        QCOMPARE(image.size(), QSize(130, 874));
        QCOMPARE(image.colorSpace(), QColorSpace(QColorSpace::SRgb));
        for (int i = 0; i < image.height(); ++i) { QCOMPARE(image.pixel(129, i), 0xff000000u + 128 + unsigned(i)); }
        decoded.clear();
        task.target_size.setWidth(120);
        QCOMPARE(read(512, 3495), image);
        QVERIFY(decoded.isEmpty());
        ++version.nanos;
        QCOMPARE(read(512, 3495), image);
        QCOMPARE(decoded.size(), 1);
        task.target_size.setWidth(258);
        QCOMPARE(read(512, 3495).height(), 1748);
        QCOMPARE(decoded.size(), 2);
        cache.clear();
        QCOMPARE(cache.bytes(), 0);
        QVERIFY(!read(512, 3495).isNull());
        QCOMPARE(decoded.size(), 3);

        QRandomGenerator random(20261230);
        for (int i = 0; i < 160; ++i)
        {
            const int d = 1 << random.bounded(4);
            task.target_size = {517 / d, 4007 / d};
            const int top = random.bounded(250) * 16;
            const int bottom = std::min(4007, top + (1 + random.bounded(120)) * 16);
            const auto result = read(top, bottom - top);
            QCOMPARE(result.height(), (bottom - top + d - 1) / d);
            for (int y = 0; y < result.height(); ++y)
            {
                QCOMPARE(result.pixel(0, y), 0xff000000u + unsigned(top / d + y));
            }
            QVERIFY(cache.bytes() <= 4 * 1024 * 1024);
        }
    }

    void bands_data()
    {
        QTest::addColumn<int>("sampling");
        QTest::addColumn<int>("scale");
        for (int sampling : {1, 2})
        {
            for (int scale : {1, 2, 4, 8}) { QTest::addRow("%d-%d", sampling, scale) << sampling << scale; }
        }
    }

    void restart_bands_data() { bands_data(); }

    void restart_bands()
    {
        QFETCH(int, sampling);
        QFETCH(int, scale);
        QTemporaryDir dir;
        const auto path = dir.filePath("restart.jpg");
        const QSize size(520, 8008);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        const auto bytes = make_jpeg(size, sampling, encoding::restart);
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();
        QImageReader reader(path);
        reader.setScaledSize(size / scale);
        const auto reference = reader.read();
        QVERIFY(!reference.isNull());
        image_file file(path, {});
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto layout = read_jpeg_layout(file);
        const auto version = image_version::read(path);
        QCOMPARE(layout.restart_interval, (size.width() + layout.block_width - 1) / layout.block_width);
        const auto position = file.pos();
        jpeg_band_cache cache;
        for (int y : {5632, 6144, 512, 7680, 0, 2048})
        {
            const QRect rows(0, y, size.width(), std::min(512, size.height() - y));
            const load_task task{1, path, size / scale, 1, size, rows};
            const auto result = cache.read(file, task, version, layout);
            QCOMPARE(file.pos(), position);
            QCOMPARE(result, reference.copy(0, y / scale, reference.width(), rows.height() / scale));
            QCOMPARE(result.colorSpace(), reference.colorSpace());
        }
    }

    void restart_overview()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("overview.jpg");
        const QSize size(257, 8195);
        const QSize target(size.width() / 8, size.height() / 8);
        for (int sampling : {1, 2})
        {
            QFile out(path);
            QVERIFY(out.open(QIODevice::WriteOnly));
            const auto bytes = make_jpeg(size, sampling, encoding::restart);
            QCOMPARE(out.write(bytes), bytes.size());
            out.close();
            QImageReader reader(path);
            reader.setScaledSize(target);
            const auto reference = reader.read();
            QVERIFY(!reference.isNull());

            bool cancel = false;
            image_file file(path, [&]() { return cancel; });
            QVERIFY(file.open(QIODevice::ReadOnly));
            const auto layout = read_jpeg_layout(file);
            auto version = image_version::read(path);
            const auto position = file.pos();
            const auto result = jpeg_band_cache::overview(file, size, version, layout);
            QCOMPARE(file.pos(), position);
            QCOMPARE(result.size(), QSize(33, 1025));
            QCOMPARE(result.scaled(target, Qt::IgnoreAspectRatio, Qt::SmoothTransformation), reference);
            QCOMPARE(result.colorSpace(), reference.colorSpace());
            cancel = true;
            QVERIFY(jpeg_band_cache::overview(file, size, version, layout).isNull());
            cancel = false;
            ++version.seconds;
            QVERIFY(jpeg_band_cache::overview(file, size, version, layout).isNull());
            QCOMPARE(file.pos(), position);
        }
    }

    void restart_markers()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("markers");
        for (const auto& tail : {"d0ff00ffd1ffd9", "d1ff00ffd1ffd9", "d0ff00ffd9", "d0ff00ffd1ff"})
        {
            QFile out(path);
            QVERIFY(out.open(QIODevice::WriteOnly));
            out.write(QByteArray(65535, 'x') + '\xff' + QByteArray::fromHex(tail));
            out.close();
            image_file file(path, {});
            QVERIFY(file.open(QIODevice::ReadOnly));
            QList<int> offsets;
            QCOMPARE(jpeg_scan_end(file, file.size(), 3, &offsets),
                     QByteArray(tail) == "d0ff00ffd1ffd9" ? file.size() - 2 : -1);
        }
    }

    void overview_checks_the_last_ac_scan()
    {
        QTemporaryDir dir;
        const auto path = dir.filePath("incomplete.jpg");
        const QSize size(512, 8192);
        auto bytes = make_jpeg(size, 1);
        QVERIFY(bytes.size() > 1024 * 1024);
        bytes.remove(bytes.size() - 1026, 1024);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();

        image_file file(path, {});
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto layout = read_jpeg_layout(file);
        QVERIFY(layout.spectral_scan > 0);
        jpeg_spectral_cache cache;
        const load_task task{1, path, size / 8, 1, size, {QPoint(), size}};
        const auto pos = file.pos();
        QVERIFY(cache.read(file, task, image_version::read(path), layout.spectral_scan).isNull());
        QCOMPARE(file.pos(), pos);
    }

    void bands()
    {
        QFETCH(int, sampling);
        QFETCH(int, scale);
        QTemporaryDir dir;
        const auto path = dir.filePath("spectral.jpg");
        const QSize size(264, 3608);
        QFile out(path);
        QVERIFY(out.open(QIODevice::WriteOnly));
        const auto bytes = make_jpeg(size, sampling);
        QCOMPARE(out.write(bytes), bytes.size());
        out.close();
        QImageReader reader(path);
        reader.setScaledSize(size / scale);
        const auto reference = reader.read();
        QVERIFY(!reference.isNull());
        bool cancel = false;
        int checks = 0;
        image_file file(path, [&]() { return cancel && ++checks > 6; });
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto layout = read_jpeg_layout(file);
        QVERIFY(layout.spectral_scan > 0);
        const auto position = file.pos();
        const auto version = image_version::read(path);
        jpeg_spectral_cache cache;
        for (int top : {0, 640, 2304, 1536, 2976})
        {
            const QRect clip(0, top, size.width(), std::min(640, size.height() - top));
            const load_task task{1, path, size / scale, 1, size, clip};
            if (top == 2304)
            {
                cancel = true;
                QVERIFY(cache.read(file, task, version, layout.spectral_scan).isNull());
                cancel = false;
            }
            QImage draft;
            const auto image = cache.read(file, task, version, layout.spectral_scan, [&](const QImage& preview) { draft = preview; });
            if (top == 2304)
            {
                QCOMPARE(draft.size(), clip.size() / 8);
                QCOMPARE(draft.colorSpace(), reference.colorSpace());
            }
            if (top == 0 || top == 640) { QVERIFY(draft.isNull()); }
            QCOMPARE(image, reference.copy(0, top / scale, reference.width(), clip.height() / scale));
            QCOMPARE(image.colorSpace(), reference.colorSpace());
            QCOMPARE(file.pos(), position);
        }
        cache.clear();
        file.close();
        QVERIFY(out.resize(bytes.size() / 2));
        QVERIFY(file.open(QIODevice::ReadOnly));
        const load_task task{1, path, size / scale, 1, size, {0, 0, size.width(), 640}};
        QVERIFY(cache.read(file, task, image_version::read(path), layout.spectral_scan).isNull());
    }
};

QTEST_GUILESS_MAIN(spectral_test)
#include "spectral_test.moc"
