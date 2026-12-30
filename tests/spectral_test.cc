#include "image_decode.h"
#include "image_loader.h"
#include "jpeg_spectral.h"
#include <QColorSpace>
#include <QImageReader>
#include <QTemporaryDir>
#include <QtTest>
#include <cstdio>
#include <cstdlib>
#include <jpeglib.h>

namespace
{
QByteArray make_spectral(QSize size, int sampling)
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
    c.scan_info = scans;
    c.num_scans = 7;
    jpeg_start_compress(&c, TRUE);
    const auto profile = QColorSpace(QColorSpace::SRgb).iccProfile();
    jpeg_write_icc_profile(&c, reinterpret_cast<const uchar*>(profile.constData()), profile.size());
    QByteArray line(3 * size.width(), Qt::Uninitialized);
    for (int y = 0; y < size.height(); ++y)
    {
        for (int i = 0; i < line.size(); ++i) { line[i] = char((i * 73 + y * 19 + i * y / 13) % 256); }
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
    void bands_data()
    {
        QTest::addColumn<int>("sampling");
        QTest::addColumn<int>("scale");
        for (int sampling : {1, 2})
        {
            for (int scale : {1, 2, 4, 8}) { QTest::addRow("%d-%d", sampling, scale) << sampling << scale; }
        }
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
        const auto bytes = make_spectral(size, sampling);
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
            const auto image = cache.read(file, task, version, layout.spectral_scan);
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
