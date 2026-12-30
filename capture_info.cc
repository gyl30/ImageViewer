#include "capture_info.h"

#include <algorithm>
#include <QByteArray>
#include <QFile>
#include <QImageReader>
#include <QtEndian>

namespace
{
constexpr quint16 kMake = 0x010F;
constexpr quint16 kModel = 0x0110;
constexpr quint16 kDateTime = 0x0132;
constexpr quint16 kExifIfd = 0x8769;
constexpr quint16 kDateTimeOriginal = 0x9003;
constexpr quint16 kDateTimeDigitized = 0x9004;

// 按文件声明的字节序读取 TIFF；越界读取一律得到 0 或空值。
class tiff_reader
{
   public:
    explicit tiff_reader(const QByteArray& data) : data_(data), big_endian_(data.startsWith("MM")) {}

    quint32 first_ifd() const
    {
        const bool valid = (big_endian_ || data_.startsWith("II")) && number<quint16>(2) == 42;
        return valid ? number<quint32>(4) : 0;
    }

    quint32 child_ifd(quint32 ifd, quint16 tag) const
    {
        constexpr quint16 kLong = 4;
        const quint64 entry = find_entry(ifd, tag, kLong);
        return entry != 0 ? number<quint32>(entry + 8) : 0;
    }

    QTransform orientation(quint32 ifd) const
    {
        constexpr quint16 kOrientation = 0x0112;
        constexpr quint16 kShort = 3;
        const quint64 entry = find_entry(ifd, kOrientation, kShort);
        if (!entry || number<quint32>(entry + 4) != 1)
        {
            return {};
        }
        switch (number<quint16>(entry + 8))
        {
            case 2: return QTransform::fromScale(-1, 1);
            case 3: return QTransform::fromScale(-1, -1);
            case 4: return QTransform::fromScale(1, -1);
            case 5: return QTransform(0, 1, 1, 0, 0, 0);
            case 6: return QTransform(0, 1, -1, 0, 0, 0);
            case 7: return QTransform(0, -1, -1, 0, 0, 0);
            case 8: return QTransform(0, -1, 1, 0, 0, 0);
            default: return {};
        }
    }

    QString text(quint32 ifd, quint16 tag) const
    {
        constexpr quint16 kAscii = 2;
        const quint64 entry = find_entry(ifd, tag, kAscii);
        if (entry == 0)
        {
            return {};
        }
        const quint64 count = number<quint32>(entry + 4);
        const quint64 offset = count <= 4 ? entry + 8 : number<quint32>(entry + 8);
        if (!contains(offset, count))
        {
            return {};
        }
        const QByteArray value = data_.mid(static_cast<qsizetype>(offset), static_cast<qsizetype>(count));
        const qsizetype end = value.indexOf('\0');
        return QString::fromUtf8(end < 0 ? value : value.left(end)).trimmed();
    }

   private:
    // 偏移与长度均来自 32 位字段，用 64 位运算避免溢出。
    bool contains(quint64 offset, quint64 size) const
    {
        const auto available = static_cast<quint64>(data_.size());
        return offset <= available && size <= available - offset;
    }

    template <typename value_type>
    value_type number(quint64 offset) const
    {
        if (!contains(offset, sizeof(value_type)))
        {
            return 0;
        }
        const char* source = data_.constData() + offset;
        return big_endian_ ? qFromBigEndian<value_type>(source) : qFromLittleEndian<value_type>(source);
    }

    // 返回目录项的偏移，未找到时为 0。
    quint64 find_entry(quint32 ifd, quint16 tag, quint16 type) const
    {
        constexpr quint64 kEntrySize = 12;
        if (ifd == 0)
        {
            return 0;
        }
        const quint16 count = number<quint16>(ifd);
        quint64 entry = quint64{ifd} + 2;
        for (quint16 i = 0; i < count && contains(entry, kEntrySize); ++i, entry += kEntrySize)
        {
            if (number<quint16>(entry) == tag && number<quint16>(entry + 2) == type)
            {
                return entry;
            }
        }
        return 0;
    }

    QByteArray data_;
    bool big_endian_;
};

// EXIF 用空格或零表示未知时间。
bool is_known_time(const QString& time)
{
    return std::any_of(time.cbegin(), time.cend(), [](QChar c) { return c >= QChar('1') && c <= QChar('9'); });
}

capture_info parse_tiff(const QByteArray& data)
{
    // 只访问 IFD0 和它指向的 Exif IFD，不跟随后续链接，因此不会循环。
    const tiff_reader reader(data);
    const quint32 ifd0 = reader.first_ifd();
    const quint32 exif = reader.child_ifd(ifd0, kExifIfd);

    capture_info info;
    info.orientation = reader.orientation(ifd0);
    info.make = reader.text(ifd0, kMake);
    info.model = reader.text(ifd0, kModel);
    for (const QString& time : {reader.text(exif, kDateTimeOriginal), reader.text(exif, kDateTimeDigitized), reader.text(ifd0, kDateTime)})
    {
        if (is_known_time(time))
        {
            info.time = time;
            break;
        }
    }
    return info;
}

template <typename Visitor>
void visit_jpeg_header(QIODevice& device, Visitor visit)
{
    constexpr uchar kStartOfScan = 0xDA;
    constexpr uchar kEndOfImage = 0xD9;
    // 限制段数，避免畸形文件用大量空段拖慢读取。
    constexpr int kMaxSegments = 4096;

    if (device.read(2) != QByteArray("\xFF\xD8", 2))
    {
        return;
    }
    for (int i = 0; i < kMaxSegments; ++i)
    {
        const QByteArray marker = device.read(2);
        if (marker.size() != 2 || marker.at(0) != '\xFF')
        {
            return;
        }
        const auto code = static_cast<uchar>(marker.at(1));
        if (code == 0xFF)
        {
            // 标记前允许填充 0xFF，退回一字节重新对齐。
            device.ungetChar('\xFF');
            continue;
        }
        if (code == kEndOfImage)
        {
            return;
        }
        const QByteArray length_bytes = device.read(2);
        if (length_bytes.size() != 2)
        {
            return;
        }
        const qint64 length = qFromBigEndian<quint16>(length_bytes.constData()) - 2;
        if (length < 0)
        {
            return;
        }
        const qint64 next = device.pos() + length;
        if (visit(code, length) || code == kStartOfScan || !device.seek(next))
        {
            return;
        }
    }
}

QByteArray jpeg_exif(QIODevice& device)
{
    QByteArray data;
    visit_jpeg_header(device, [&](uchar code, qint64 length)
    {
        const QByteArray signature("Exif\0\0", 6);
        if (code != 0xE1 || length < signature.size() || device.read(signature.size()) != signature) { return false; }
        data = device.read(length - signature.size());
        return true;
    });
    return data;
}

QByteArray chunked_exif(QFile& file, bool png, qint64 end)
{
    constexpr quint32 kMaxExifBytes = 8 * 1024 * 1024;
    for (int i = 0; i < 4096 && file.pos() <= end - 8; ++i)
    {
        const QByteArray header = file.read(8);
        if (header.size() != 8) { break; }
        const auto type = png ? header.right(4) : header.left(4);
        if (png && type == "IEND") { break; }
        const quint32 size = png ? qFromBigEndian<quint32>(header.constData())
                                : qFromLittleEndian<quint32>(header.constData() + 4);
        // PNG 块尾是 CRC，RIFF 奇数字节块末尾有一个填充字节。
        const qint64 span = qint64{size} + (png ? 4 : size % 2);
        if (span > end - file.pos()) { break; }
        if (type == (png ? "eXIf" : "EXIF"))
        {
            if (size > kMaxExifBytes) { break; }
            QByteArray data = file.read(size);
            if (data.size() != size) { break; }
            if (data.startsWith(QByteArray("Exif\0\0", 6))) { data.remove(0, 6); }
            return data;
        }
        if (!file.seek(file.pos() + span)) { break; }
    }
    return {};
}
}    // namespace

qint64 jpeg_layout::coefficient_bytes(QSize size) const
{
    if (!blocks || size.isEmpty() || size.width() > 65535 || size.height() > 65535) { return 64LL << 20; }
    const qint64 across = (size.width() + block_width - 1) / block_width;
    const qint64 down = (size.height() + block_height - 1) / block_height;
    return across * down * blocks * 128;
}

jpeg_layout read_jpeg_layout(QIODevice& device)
{
    jpeg_layout result;
    int components = 0;
    bool baseline = false;
    visit_jpeg_header(device, [&](uchar code, qint64 length)
    {
        if ((code == 0xC0 || code == 0xC1 || code == 0xC2) && length >= 6)
        {
            if (components) { result = {}; return true; }
            const auto offset = device.pos();
            const auto frame = device.read(std::min<qint64>(length, 18));
            if (frame.size() < 6) { return true; }
            components = uchar(frame[5]);
            baseline = code != 0xC2;
            if ((components != 1 && components != 3) || length != 6 + components * 3 ||
                frame.size() != length || frame[0] != 8) { return false; }
            for (int i = 0; i < components; ++i)
            {
                const int sampling = uchar(frame[7 + 3 * i]);
                const int x = sampling >> 4, y = sampling & 15;
                if (x < 1 || x > 2 || y < 1 || y > 2) { result = {}; return false; }
                result.blocks += x * y;
                result.block_width = std::max(result.block_width, 8 * x);
                result.block_height = std::max(result.block_height, 8 * y);
            }
            result.height_offset = offset + 1;
            result.progressive = !baseline;
        }
        else if (code == 0xdd && length == 2)
        {
            const auto interval = device.read(2);
            if (interval.size() == 2) { result.restart_interval = qFromBigEndian<quint16>(interval.constData()); }
        }
        else if (code == 0xDA && length >= 1 && components > 0)
        {
            const auto start = device.pos() - 4;
            result.entropy_start = device.pos() + length;
            const auto scan = device.read(std::min<qint64>(length, 10));
            result.sequential = baseline && !scan.isEmpty() && uchar(scan[0]) == components;
            if (!baseline && components == 3 && start <= 65536 && length == 10 && scan.size() == 10 &&
                scan[0] == 3 && !scan[7] && !scan[8] && !scan[9])
            {
                result.spectral_scan = int(start);
            }
        }
        return false;
    });
    return result;
}

bool is_streaming_jpeg(QIODevice& device)
{
    return read_jpeg_layout(device).sequential;
}

capture_info read_capture_info(const QString& path)
{
    QFile file(path);
    // PNG 块头只有 8 字节，跨越像素块时避免每次重新预读 16 KiB。
    if (!file.open(QIODevice::ReadOnly | QIODevice::Unbuffered))
    {
        return {};
    }
    const QByteArray header = file.peek(21);
    if (header.startsWith("\x89PNG\r\n\x1a\n") && file.seek(8))
    {
        return parse_tiff(chunked_exif(file, true, file.size()));
    }
    if (header.size() == 21 && header.startsWith("RIFF") && header.mid(8, 8) == "WEBPVP8X" &&
        (header[20] & 0x08) && file.seek(12))
    {
        const qint64 end = 8LL + qFromLittleEndian<quint32>(header.constData() + 4);
        if (end > file.size()) { return {}; }
        return parse_tiff(chunked_exif(file, false, end));
    }
    return parse_tiff(jpeg_exif(file));
}

image_orientation read_orientation(QImageReader& reader, const QString& path)
{
    const auto native = reader.transformation();
    const auto format = reader.format();
    if (native != QImageIOHandler::TransformationNone || (format != "png" && format != "webp"))
    {
        return {native.testFlag(QImageIOHandler::TransformationRotate90), {}};
    }
    const QTransform correction = read_capture_info(path).orientation;
    return {correction.m11() == 0, correction};
}

void capture_info::fill_missing(QImageReader& reader)
{
    if (time.isEmpty())
    {
        for (const char* key : {"DateTimeOriginal", "DateTimeDigitized", "DateTime"})
        {
            const QString value = reader.text(QString::fromLatin1(key)).trimmed();
            if (is_known_time(value))
            {
                time = value;
                break;
            }
        }
    }
    if (make.isEmpty()) { make = reader.text("Make").trimmed(); }
    if (model.isEmpty()) { model = reader.text("Model").trimmed(); }
    if (model.isEmpty()) { model = reader.text("CameraModelName").trimmed(); }
}
