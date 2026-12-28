#include <QFile>
#include <QtEndian>
#include "capture_info.h"
#include "test_main.h"

namespace
{
constexpr quint16 kAscii = 2;
constexpr quint16 kLong = 4;
const QByteArray kSoi = QByteArray::fromHex("ffd8");
const QByteArray kScan = QByteArray::fromHex("ffda0002");

struct ifd_entry
{
    quint16 tag;
    quint16 type;
    quint32 count;
    QByteArray value;
};

struct tiff_builder
{
    bool big_endian;

    QByteArray u16(quint16 value) const
    {
        QByteArray bytes(2, '\0');
        big_endian ? qToBigEndian(value, bytes.data()) : qToLittleEndian(value, bytes.data());
        return bytes;
    }

    QByteArray u32(quint32 value) const
    {
        QByteArray bytes(4, '\0');
        big_endian ? qToBigEndian(value, bytes.data()) : qToLittleEndian(value, bytes.data());
        return bytes;
    }

    QByteArray header(quint32 ifd0) const { return QByteArray(big_endian ? "MM" : "II") + u16(42) + u32(ifd0); }

    // 超过 4 字节的值紧跟在 IFD 之后。
    QByteArray ifd(quint32 offset, const QList<ifd_entry>& entries) const
    {
        QByteArray table = u16(static_cast<quint16>(entries.size()));
        QByteArray values;
        const auto values_offset = static_cast<quint32>(offset + 2 + entries.size() * 12 + 4);
        for (const ifd_entry& entry : entries)
        {
            table += u16(entry.tag) + u16(entry.type) + u32(entry.count);
            if (entry.value.size() <= 4)
            {
                table += entry.value.leftJustified(4, '\0');
                continue;
            }
            table += u32(values_offset + static_cast<quint32>(values.size()));
            values += entry.value;
        }
        return table + u32(0) + values;
    }

    QByteArray tiff(QList<ifd_entry> ifd0, const QList<ifd_entry>& exif) const
    {
        constexpr quint32 kExifOffset = 8;
        const QByteArray exif_ifd = ifd(kExifOffset, exif);
        const auto ifd0_offset = static_cast<quint32>(kExifOffset + exif_ifd.size());
        ifd0.append({0x8769, kLong, 1, u32(kExifOffset)});
        return header(ifd0_offset) + exif_ifd + ifd(ifd0_offset, ifd0);
    }
};

ifd_entry ascii(quint16 tag, QByteArray text)
{
    text.append('\0');
    return {tag, kAscii, static_cast<quint32>(text.size()), text};
}

QByteArray segment(char marker, const QByteArray& payload)
{
    QByteArray length(2, '\0');
    qToBigEndian(static_cast<quint16>(payload.size() + 2), length.data());
    return QByteArray("\xff") + marker + length + payload;
}

QByteArray exif_segment(const QByteArray& tiff) { return segment('\xe1', QByteArray("Exif\0\0", 6) + tiff); }
QByteArray jpeg(const QByteArray& tiff) { return kSoi + exif_segment(tiff) + kScan; }
}    // namespace

class capture_info_test : public QObject
{
    Q_OBJECT

   private slots:
    void init() { QVERIFY(directory_.isValid()); }

    void reads_fields_in_both_byte_orders_data() { add_byte_orders(); }
    void reads_fields_in_both_byte_orders()
    {
        QFETCH(bool, big_endian);
        const tiff_builder builder{big_endian};
        const capture_info info =
            read(jpeg(builder.tiff({ascii(0x010f, "Canon"), ascii(0x0110, "Canon EOS R5"), ascii(0x0132, "2024:03:03 03:03:03")},
                                   {ascii(0x9003, "2024:01:01 01:01:01"), ascii(0x9004, "2024:02:02 02:02:02")})));
        QCOMPARE(info.make, QString("Canon"));
        QCOMPARE(info.model, QString("Canon EOS R5"));
        QCOMPARE(info.time, QString("2024:01:01 01:01:01"));
    }

    void prefers_the_earliest_capture_step_data()
    {
        QTest::addColumn<QString>("original");
        QTest::addColumn<QString>("digitized");
        QTest::addColumn<QString>("modified");
        QTest::addColumn<QString>("expected");
        const QString a = "2024:01:01 01:01:01";
        const QString b = "2024:02:02 02:02:02";
        const QString c = "2024:03:03 03:03:03";
        QTest::newRow("original") << a << b << c << a;
        QTest::newRow("digitized") << QString() << b << c << b;
        QTest::newRow("modified") << QString() << QString() << c << c;
        QTest::newRow("none") << QString() << QString() << QString() << QString();
        // EXIF 规定未知时间以空格填充，部分设备写全零。
        QTest::newRow("blank original") << QString("    :  :     :  :  ") << b << c << b;
        QTest::newRow("zero original") << QString("0000:00:00 00:00:00") << b << c << b;
    }
    void prefers_the_earliest_capture_step()
    {
        QFETCH(QString, original);
        QFETCH(QString, digitized);
        QFETCH(QString, modified);
        QFETCH(QString, expected);
        QList<ifd_entry> ifd0{ascii(0x010f, "Canon")};
        QList<ifd_entry> exif;
        if (!modified.isEmpty())
        {
            ifd0.append(ascii(0x0132, modified.toLatin1()));
        }
        if (!original.isEmpty())
        {
            exif.append(ascii(0x9003, original.toLatin1()));
        }
        if (!digitized.isEmpty())
        {
            exif.append(ascii(0x9004, digitized.toLatin1()));
        }
        const capture_info info = read(jpeg(tiff_builder{false}.tiff(ifd0, exif)));
        QCOMPARE(info.time, expected);
        QCOMPARE(info.make, QString("Canon"));
        QCOMPARE(info.model, QString());
    }

    void reads_modified_time_without_exif_ifd()
    {
        const tiff_builder builder{true};
        const capture_info info = read(jpeg(builder.header(8) + builder.ifd(8, {ascii(0x0132, "2024:03:03 03:03:03")})));
        QCOMPARE(info.time, QString("2024:03:03 03:03:03"));
    }

    void reads_inline_values_data() { add_byte_orders(); }
    void reads_inline_values()
    {
        QFETCH(bool, big_endian);
        const capture_info info = read(jpeg(tiff_builder{big_endian}.tiff({ascii(0x010f, "LGE"), {0x0110, kAscii, 4, QByteArray("X100")}}, {})));
        QCOMPARE(info.make, QString("LGE"));
        QCOMPARE(info.model, QString("X100"));
    }

    void trims_padding()
    {
        const capture_info info = read(jpeg(tiff_builder{false}.tiff({ascii(0x010f, QByteArray("NIKON  \0\0\0", 10)), ascii(0x0110, "D850   ")},
                                                                     {ascii(0x9003, " 2024:01:01 01:01:01 ")})));
        QCOMPARE(info.make, QString("NIKON"));
        QCOMPARE(info.model, QString("D850"));
        QCOMPARE(info.time, QString("2024:01:01 01:01:01"));
    }

    void png_metadata_after_skipped_payload()
    {
        const tiff_builder be{true};
        for (bool big : {false, true})
        {
            const auto exif = tiff_builder{big}.tiff({ascii(0x010f, "Canon")}, {});
            for (int size : {0, 1, 4096, 16383, 16384, 16385, 65536})
            {
                QByteArray png("\x89PNG\r\n\x1a\n", 8);
                png += be.u32(size) + "IDAT" + QByteArray(size, 'x') + QByteArray(4, '\0');
                png += be.u32(exif.size()) + "eXIf" + exif + QByteArray(4, '\0');
                QCOMPARE(read(png).make, QString("Canon"));
                for (int missing : {1, 4, 5}) { verify_empty(read(png.chopped(missing))); }
            }
        }
    }

    void reads_chunk_metadata()
    {
        for (const auto* name : {"6.png", "7.webp", "5prefix.webp", "8anim.webp"})
        {
            const QString fixture = QString("fixtures/orientation/") + name;
            QFile file(QFINDTESTDATA(qPrintable(fixture)));
            QVERIFY(file.open(QIODevice::ReadOnly));
            const QByteArray data = file.readAll();
            const auto info = read(data);
            QCOMPARE(info.make, QString("Acme"));
            QCOMPARE(info.model, QString("A12"));
            QCOMPARE(info.orientation.m11(), 0.);
            const bool png = data.startsWith("\x89PNG");
            const auto chunk = data.indexOf(png ? "eXIf" : "EXIF");
            QVERIFY(chunk > 4);
            verify_empty(read(data.left(chunk + 10)));
            QByteArray oversized = data;
            oversized.replace(chunk + (png ? -4 : 4), 4, QByteArray(4, '\xff'));
            verify_empty(read(oversized));
        }
    }

    void skips_other_segments()
    {
        const QByteArray exif = exif_segment(tiff_builder{false}.tiff({ascii(0x010f, "Canon")}, {}));
        const QByteArray app0 = segment('\xe0', QByteArray("JFIF\0", 5) + QByteArray(9, '\0'));
        const QByteArray xmp = segment('\xe1', QByteArray("http://ns.adobe.com/xap/1.0/\0<x/>", 33));
        const QByteArray profile = segment('\xe2', QByteArray(65533, '\xff'));
        const QByteArray table = segment('\xdb', QByteArray(65, '\1'));
        QCOMPARE(read(kSoi + app0 + xmp + profile + QByteArray(3, '\xff') + exif + table + kScan).make, QString("Canon"));
        QCOMPARE(read(kSoi + exif + xmp + app0 + kScan).make, QString("Canon"));
    }

    void stops_at_scan()
    {
        const QByteArray exif = exif_segment(tiff_builder{false}.tiff({ascii(0x010f, "Canon")}, {}));
        QCOMPARE(read(kSoi + exif + kScan).make, QString("Canon"));
        verify_empty(read(kSoi + kScan + exif));
    }

    void rejects_other_formats()
    {
        const QByteArray tiff = tiff_builder{false}.tiff({ascii(0x010f, "Canon")}, {});
        QCOMPARE(read(jpeg(tiff)).make, QString("Canon"));
        verify_empty(read({}));
        verify_empty(read(tiff));
        verify_empty(read(QByteArray::fromHex("89504e470d0a1a0a") + exif_segment(tiff)));
        verify_empty(read(kSoi + segment('\xe1', "Exif") + kScan));
        verify_empty(read(jpeg("XX" + tiff.mid(2))));
        verify_empty(read(jpeg(tiff.left(2) + QByteArray(2, '\0') + tiff.mid(4))));
        verify_empty(read_capture_info(directory_.filePath("missing.jpg")));
    }

    void truncated_files_never_yield_partial_text()
    {
        const QString time = "2024:01:01 01:01:01";
        const QByteArray bytes =
            jpeg(tiff_builder{true}.tiff({ascii(0x010f, "Canon"), ascii(0x0110, "Canon EOS R5")}, {ascii(0x9003, time.toLatin1())}));
        QCOMPARE(read(bytes).model, QString("Canon EOS R5"));
        for (qsizetype size = 0; size < bytes.size(); ++size)
        {
            const capture_info info = read(bytes.left(size));
            QVERIFY2(info.make.isEmpty() || info.make == "Canon", qPrintable(info.make));
            QVERIFY2(info.model.isEmpty() || info.model == "Canon EOS R5", qPrintable(info.model));
            QVERIFY2(info.time.isEmpty() || info.time == time, qPrintable(info.time));
        }
    }

    void ignores_out_of_range_offsets_data() { add_byte_orders(); }
    void ignores_out_of_range_offsets()
    {
        QFETCH(bool, big_endian);
        const tiff_builder builder{big_endian};
        for (const quint32 offset : {0x7fffffffu, 0x80000000u, 0xfffffff0u, 0xffffffffu})
        {
            // 内联写入 4 字节偏移，但声明更长的字符串。
            const ifd_entry bad_offset{0x010f, kAscii, 20, builder.u32(offset)};
            const ifd_entry bad_count{0x010f, kAscii, offset, builder.u32(8)};
            const ifd_entry bad_pointer{0x8769, kLong, 1, builder.u32(offset)};
            const ifd_entry model = ascii(0x0110, "D850");
            for (const ifd_entry& bad : {bad_offset, bad_count, bad_pointer})
            {
                const capture_info info = read(jpeg(builder.header(8) + builder.ifd(8, {bad, model})));
                QCOMPARE(info.make, QString());
                QCOMPARE(info.time, QString());
        QVERIFY(info.orientation.isIdentity());
                QCOMPARE(info.model, QString("D850"));
            }
            verify_empty(read(jpeg(builder.header(offset) + builder.ifd(8, {model}))));
        }
    }

    void self_referencing_ifd_terminates()
    {
        const tiff_builder builder{false};
        const capture_info info = read(jpeg(builder.header(8) + builder.ifd(8, {ascii(0x010f, "Canon"), {0x8769, kLong, 1, builder.u32(8)}})));
        QCOMPARE(info.make, QString("Canon"));
        QCOMPARE(info.time, QString());
        QVERIFY(info.orientation.isIdentity());
    }

   private:
    static void add_byte_orders()
    {
        QTest::addColumn<bool>("big_endian");
        QTest::newRow("little endian") << false;
        QTest::newRow("big endian") << true;
    }

    static void verify_empty(const capture_info& info)
    {
        QCOMPARE(info.make, QString());
        QCOMPARE(info.model, QString());
        QCOMPARE(info.time, QString());
        QVERIFY(info.orientation.isIdentity());
    }

    capture_info read(const QByteArray& bytes)
    {
        QFile file(directory_.filePath("image.jpg"));
        if (!file.open(QIODevice::WriteOnly) || file.write(bytes) != bytes.size())
        {
            qFatal("无法写入测试图片");
        }
        file.close();
        return read_capture_info(file.fileName());
    }

    QTemporaryDir directory_;
};

int main(int argc, char** argv) { return run_isolated_test<capture_info_test>(argc, argv); }

#include "capture_info_test.moc"
