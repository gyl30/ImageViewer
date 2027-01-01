#include "png_thumbnail.h"
#include "discard_pages.h"

#include <QColorSpace>
#include <QImageReader>
#include <QIODevice>
#include <QRgba64>
#include <QScopeGuard>
#include <QtEndian>
#include <algorithm>
#include <array>
#include <cstring>
#include <libdeflate.h>
#include <memory>
#include <new>
#include <utility>
#include <vector>
#include <zlib.h>

namespace
{
QByteArrayView take_chunk(QByteArrayView& bytes, QByteArrayView type)
{
    if (bytes.size() < 12 || bytes.sliced(4, 4) != type) { return {}; }
    const qsizetype length = qFromBigEndian<quint32>(bytes.data());
    if (length < 0 || length > bytes.size() - 12 ||
        libdeflate_crc32(0, bytes.data() + 4, length + 4) != qFromBigEndian<quint32>(bytes.data() + 8 + length))
    {
        return {};
    }
    const auto data = bytes.sliced(8, length);
    bytes = bytes.sliced(12 + length);
    return data;
}

bool valid_keyword(QByteArrayView key)
{
    if (key.isEmpty() || key.size() > 79 || key.front() == ' ' || key.back() == ' ' || key.contains("  ")) { return false; }
    for (uchar c : key)
    {
        if (c < 32 || (c > 126 && c < 161)) { return false; }
    }
    return true;
}

QColorSpace read_profile(QByteArrayView data)
{
    const auto end = data.indexOf('\0');
    if (end < 1 || !valid_keyword(data.first(end)) || data.size() <= end + 2 || data[end + 1] != 0) { return {}; }
    data = data.sliced(end + 2);
    uLongf size = 64 * 1024;
    QByteArray profile(size, Qt::Uninitialized);
    if (uncompress(reinterpret_cast<Bytef*>(profile.data()), &size,
                   reinterpret_cast<const Bytef*>(data.data()), data.size()) != Z_OK) { return {}; }
    profile.resize(size);
    if (size < 132 || qFromBigEndian<quint32>(profile.constData()) != size ||
        profile.mid(16, 4) != "RGB " || profile.mid(36, 4) != "acsp") { return {}; }
    return QColorSpace::fromIccProfile(profile);
}

// 与 Qt 平滑缩小 64 位图像的定点权重一致：每个目标像素的权重和为 1 << 14。
struct scale_span
{
    int first;
    int count;
    quint32 head;
    quint32 body;
    quint32 tail;

    [[nodiscard]] quint32 weight(int index) const
    {
        return index == 0 ? head : (index == count - 1 ? tail : body);
    }
};

std::vector<scale_span> scale_spans(int source, int target)
{
    constexpr int kOne = 1 << 14;
    const qint64 step = (qint64{source} << 16) / target;
    const int body = static_cast<int>(((qint64{target} << 14) + source - 1) / source);
    std::vector<scale_span> spans(target);
    qint64 position = 0;
    for (auto& span : spans)
    {
        const int head = static_cast<int>(((0x10000 - (position & 0xffff)) * body) >> 16);
        const int rest = kOne - head;
        const int following = (rest + body - 1) / body;
        span = {static_cast<int>(position >> 16), 1 + following, quint32(head), quint32(body), quint32(rest - (following - 1) * body)};
        if (span.first + span.count > source) { return {}; }
        position += step;
    }
    return spans;
}

// 按顺序接收预乘后的原图行，只保留尚未完成的目标行。
class row_scaler
{
   public:
    // 权重表与各行累加缓冲的字节数，不含输出图像。
    [[nodiscard]] static qint64 scratch_bytes(QSize target)
    {
        return target.width() * qint64{sizeof(scale_span) + 4 * sizeof(quint32) + 8 * sizeof(quint64)} +
               target.height() * qint64{sizeof(scale_span)};
    }

    row_scaler(QSize source, QSize target)
        : columns_(scale_spans(source.width(), target.width())), rows_(scale_spans(source.height(), target.height())),
          line_(4 * target.width()), sums_(4 * target.width()), next_sums_(4 * target.width()),
          image_(target, QImage::Format_RGBA64_Premultiplied)
    {
    }

    [[nodiscard]] bool is_valid() const { return !columns_.empty() && !rows_.empty() && !image_.isNull(); }

    void add(const QRgba64* pixels)
    {
        const int y = source_y_++;
        if (target_y_ == image_.height() || y < rows_[target_y_].first) { return; }
        shrink(pixels);
        accumulate(rows_[target_y_], y, sums_);
        // 缩小超过一半时，一行原图最多跨两个目标行。
        const int next = target_y_ + 1;
        if (next < image_.height() && y >= rows_[next].first) { accumulate(rows_[next], y, next_sums_); }
        if (y == rows_[target_y_].first + rows_[target_y_].count - 1) { finish_row(); }
    }

    [[nodiscard]] QImage take() { return target_y_ == image_.height() ? std::move(image_) : QImage(); }

   private:
    void shrink(const QRgba64* pixels)
    {
        auto* output = line_.data();
        for (const auto& span : columns_)
        {
            std::array<quint32, 4> sum{};
            for (int index = 1; index < span.count - 1; ++index) { add_pixel(sum, pixels[span.first + index], 1); }
            for (auto& channel : sum) { channel *= span.body; }
            add_pixel(sum, pixels[span.first], span.head);
            if (span.count > 1) { add_pixel(sum, pixels[span.first + span.count - 1], span.tail); }
            output = std::copy(sum.cbegin(), sum.cend(), output);
        }
    }

    static void add_pixel(std::array<quint32, 4>& sum, QRgba64 pixel, quint32 weight)
    {
        sum[0] += pixel.red() * weight;
        sum[1] += pixel.green() * weight;
        sum[2] += pixel.blue() * weight;
        sum[3] += pixel.alpha() * weight;
    }

    void accumulate(const scale_span& span, int y, std::vector<quint64>& sums)
    {
        const quint64 weight = span.weight(y - span.first);
        for (size_t i = 0; i < line_.size(); ++i) { sums[i] += line_[i] * weight; }
    }

    void finish_row()
    {
        auto* output = image_.scanLine(target_y_++);
        const auto channel = [](quint64 sum) { return static_cast<quint16>(sum >> 28); };
        for (size_t i = 0; i < sums_.size(); i += 4, output += sizeof(QRgba64))
        {
            const auto pixel = qRgba64(channel(sums_[i]), channel(sums_[i + 1]), channel(sums_[i + 2]), channel(sums_[i + 3]));
            std::memcpy(output, &pixel, sizeof(pixel));
        }
        sums_.swap(next_sums_);
        std::fill(next_sums_.begin(), next_sums_.end(), 0);
    }

    const std::vector<scale_span> columns_;
    const std::vector<scale_span> rows_;
    std::vector<quint32> line_;
    std::vector<quint64> sums_;
    std::vector<quint64> next_sums_;
    QImage image_;
    int source_y_ = 0;
    int target_y_ = 0;
};

// 全不透明的行无需预乘，直接返回。
void premultiply_row(std::vector<QRgba64>& row)
{
    quint16 alpha_mask = 0xffff;
    for (const auto pixel : row) { alpha_mask &= pixel.alpha(); }
    if (alpha_mask == 0xffff) { return; }
    for (auto& pixel : row) { pixel = pixel.premultiplied(); }
}

qsizetype batch_rows(QSize size)
{
    constexpr qsizetype kBatchBytes = 128 * 1024;
    return std::clamp<qsizetype>(kBatchBytes / (qsizetype{size.width()} * 8 + 1), 1, size.height());
}

// 极端狭长的图可能一行就占去大量内存，临时空间超限时改用整图解码。
constexpr qint64 kMaxScratchBytes = 1024 * 1024;

bool can_stream(QSize size, QSize target)
{
    // Qt 6.4 的透明通道缩放与逐行预乘结果不同，使用整图缩放。
    if (QT_VERSION < QT_VERSION_CHECK(6, 5, 0)) { return false; }
    if (2LL * target.width() >= size.width() || 2LL * target.height() >= size.height()) { return false; }
    const qint64 stride = qint64{size.width()} * 8;
    return batch_rows(size) * (stride + 1) + 2 * stride + row_scaler::scratch_bytes(target) <= kMaxScratchBytes;
}

int paeth(int a, int b, int c)
{
    const int da = std::abs(b - c), db = std::abs(a - c), dc = std::abs(a + b - 2 * c);
    if (da <= db && da <= dc) { return a; }
    return db <= dc ? b : c;
}

bool unfilter(uchar filter, uchar* data, const uchar* above, int stride)
{
    constexpr int bpp = 8;
    if (filter == 0) { return true; }
    if (filter == 2)
    {
        for (int i = 0; i < stride; ++i) { data[i] += above[i]; }
        return true;
    }
    if (filter == 1)
    {
        for (int i = bpp; i < stride; ++i) { data[i] += data[i - bpp]; }
        return true;
    }
    if (filter != 3 && filter != 4) { return false; }
    for (int i = 0; i < bpp; ++i) { data[i] += filter == 3 ? above[i] / 2 : above[i]; }
    for (int i = bpp; i < stride; ++i)
    {
        const int left = data[i - bpp];
        data[i] += filter == 3 ? (left + above[i]) / 2 : paeth(left, above[i], above[i - bpp]);
    }
    return true;
}

QImage read_scaled_pixels(QByteArrayView compressed, QSize size, QSize target, const std::atomic_bool& interrupted)
{
    constexpr qsizetype kHeaderBytes = 2;
    constexpr qsizetype kTrailerBytes = 4;
    if (compressed.size() <= kHeaderBytes + kTrailerBytes) { return {}; }
    const auto header = qFromBigEndian<quint16>(compressed.data());
    // deflate、窗口不超过 32 KiB、无预置字典，且头部校验正确。
    if ((header & 0x0f00) != 0x0800 || header >> 12 > 7 || (header & 0x20) != 0 || header % 31 != 0) { return {}; }
    const int stride = size.width() * 8;
    const int max_rows = static_cast<int>(batch_rows(size));
    std::vector<uchar> batch(max_rows * (stride + 1));
    std::vector<uchar> previous(stride);
    std::vector<QRgba64> row(size.width());
    row_scaler scaler(size, target);
    if (!scaler.is_valid()) { return {}; }

    z_stream stream{};
    // 自行处理 zlib 外壳，Adler-32 交给 libdeflate 的向量实现。
    if (inflateInit2(&stream, -MAX_WBITS) != Z_OK) { return {}; }
    const auto close = qScopeGuard([&] { inflateEnd(&stream); });
    stream.next_in = reinterpret_cast<Bytef*>(const_cast<char*>(compressed.data() + kHeaderBytes));
    stream.avail_in = static_cast<uInt>(compressed.size() - kHeaderBytes - kTrailerBytes);
    quint32 checksum = 1;
    int status = Z_OK;
    for (int y = 0; y < size.height();)
    {
        if (interrupted) { return {}; }
        const int count = std::min(max_rows, size.height() - y);
        stream.next_out = batch.data();
        stream.avail_out = static_cast<uInt>(count * (stride + 1));
        status = inflate(&stream, Z_NO_FLUSH);
        if (stream.avail_out != 0 || (status != Z_OK && status != Z_STREAM_END)) { return {}; }
        checksum = libdeflate_adler32(checksum, batch.data(), count * (stride + 1));
        const uchar* above = previous.data();
        for (int index = 0; index < count; ++index, ++y)
        {
            auto* input = batch.data() + index * (stride + 1);
            if (!unfilter(*input, input + 1, above, stride)) { return {}; }
            above = input + 1;
            qFromBigEndian<quint16>(above, stride / 2, row.data());
            premultiply_row(row);
            scaler.add(row.data());
        }
        // 滤波依赖上一行的原始字节，跨批次只需保留末行。
        std::memcpy(previous.data(), above, stride);
    }
    // 确认压缩流恰好结束，没有多余像素或尾随数据。
    if (status != Z_STREAM_END)
    {
        Bytef extra = 0;
        stream.next_out = &extra;
        stream.avail_out = 1;
        if (inflate(&stream, Z_FINISH) != Z_STREAM_END || stream.avail_out != 1) { return {}; }
    }
    const auto trailer = compressed.last(kTrailerBytes);
    return stream.avail_in == 0 && checksum == qFromBigEndian<quint32>(trailer.data()) ? scaler.take() : QImage();
}

QImage read_pixels(QByteArrayView compressed, QSize size)
{
    Bytef first = 0;
    uLongf count = 1;
    if (uncompress(&first, &count, reinterpret_cast<const Bytef*>(compressed.data()), compressed.size()) != Z_BUF_ERROR ||
        count != 1 || first != 0) { return {}; }
    const qsizetype stride = qsizetype{size.width()} * 8;
    const qsizetype length = (stride + 1) * size.height();
    std::unique_ptr<libdeflate_decompressor, decltype(&libdeflate_free_decompressor)>
        decoder(libdeflate_alloc_decompressor(), libdeflate_free_decompressor);
    if (!decoder) { return {}; }
    std::unique_ptr<uchar[]> pixels(new (std::nothrow) uchar[length + stride]);
    if (!pixels) { return {}; }
    auto* input = pixels.get() + stride;
    size_t consumed = 0;
    if (libdeflate_zlib_decompress_ex(decoder.get(), compressed.data(), compressed.size(), input, length,
                                      &consumed, nullptr) != LIBDEFLATE_SUCCESS ||
        consumed != static_cast<size_t>(compressed.size()))
    {
        return {};
    }
    for (int y = 0; y < size.height(); ++y)
    {
        if (input[y * (stride + 1)] != 0)
        {
            discard_pages(pixels.get(), length + stride);
            return {};
        }
    }
    quint16 alpha_mask = 0xffff;
    for (int y = 0; y < size.height(); ++y)
    {
        auto* row = pixels.get() + y * stride;
        qFromBigEndian<quint16>(input + 1, stride / 2, row);
        for (qsizetype offset = 6; offset < stride; offset += 8)
        {
            quint16 alpha;
            std::memcpy(&alpha, row + offset, sizeof(alpha));
            alpha_mask &= alpha;
        }
        input += stride + 1;
    }
    const auto format = alpha_mask == 0xffff ? QImage::Format_RGBA64_Premultiplied : QImage::Format_RGBA64;
    QImage result(pixels.get(), size.width(), size.height(), format,
                  [](void* p) { delete[] static_cast<uchar*>(p); }, pixels.get());
    if (!result.isNull()) { pixels.release(); }
    return result;
}

bool within_budget(QSize size, qint64 length)
{
    constexpr qint64 pixel_budget = 32 * 1024 * 1024;
    if (size.width() < 8 || size.height() < 8 || length < 57) { return false; }
    const auto pixels = qint64{size.width()} * size.height();
    return pixels <= pixel_budget / 8 && pixel_budget - 8 * pixels >= size.height() + 8LL * size.width() &&
           length <= 2 * pixels;
}
}

qint64 png_stream_bytes(QSize size, QSize target, qint64 file_bytes)
{
    if (!within_budget(size, file_bytes) || target.isEmpty()) { return 0; }
    const auto scaled = size.scaled(target, Qt::KeepAspectRatio).expandedTo(QSize(1, 1));
    if (!can_stream(size, scaled)) { return 0; }
    // 压缩文件、逐行滤波和缩放临时空间、64 位缩略图及显示格式转换。
    return file_bytes + kMaxScratchBytes + 12LL * scaled.width() * scaled.height();
}

QImage read_png_thumbnail(QImageReader& reader, const QSize& target, bool stream_only, const std::atomic_bool& interrupted)
{
    const auto size = reader.size();
    auto* device = reader.device();
    if (!device || device->isSequential()) { return {}; }
    const auto length = device->size();
    if (!within_budget(size, length)) { return {}; }
    const auto scaled = target.isEmpty() ? size : size.scaled(target, Qt::KeepAspectRatio).expandedTo(QSize(1, 1));
    const bool stream = can_stream(size, scaled);
    if (stream_only && !stream) { return {}; }
    if (reader.transformation() != QImageIOHandler::TransformationNone ||
        reader.imageFormat() != QImage::Format_RGBA64) { return {}; }
    const auto position = device->pos();
    if (!device->seek(0)) { return {}; }
    auto file = device->read(length);
    if (!device->seek(position) || file.size() != length || !file.startsWith("\x89PNG\r\n\x1a\n")) { return {}; }
    auto* compressed = file.data();
    const auto release = qScopeGuard([&]
    {
        if (length >= 1024 * 1024) { discard_pages(compressed, length); }
    });
    auto bytes = QByteArrayView(file).sliced(8);
    const auto header = take_chunk(bytes, "IHDR");
    if (header.size() != 13 || qFromBigEndian<quint32>(header.data()) != quint32(size.width()) ||
        qFromBigEndian<quint32>(header.data() + 4) != quint32(size.height()) ||
        header.sliced(8) != QByteArrayView("\x10\x06\0\0\0", 5)) { return {}; }

    QColorSpace color;
    if (const auto profile = take_chunk(bytes, "iCCP"); !profile.isNull())
    {
        color = read_profile(profile);
        if (!color.isValid()) { return {}; }
    }
    QString key, text;
    if (const auto chunk = take_chunk(bytes, "iTXt"); !chunk.isNull())
    {
        const auto end = chunk.indexOf('\0');
        if (end < 1 || !valid_keyword(chunk.first(end)) || chunk.size() > 65536 || chunk.size() <= end + 5 ||
            chunk.sliced(end, 5) != QByteArrayView("\0\0\0\0\0", 5)) { return {}; }
        key = QString::fromLatin1(chunk.first(end));
        const auto value = chunk.sliced(end + 5);
        if (value.contains('\0')) { return {}; }
        text = QString::fromUtf8(value);
        if (text.toUtf8() != value) { return {}; }
    }
    qsizetype compressed_size = 0;
    for (auto chunk = take_chunk(bytes, "IDAT"); !chunk.isNull(); chunk = take_chunk(bytes, "IDAT"))
    {
        std::memmove(compressed + compressed_size, chunk.data(), chunk.size());
        compressed_size += chunk.size();
    }
    const auto end = take_chunk(bytes, "IEND");
    if (compressed_size == 0 || end.isNull() || !end.isEmpty()) { return {}; }

    auto image = stream ? read_scaled_pixels({compressed, compressed_size}, size, scaled, interrupted)
                        : read_pixels({compressed, compressed_size}, size);
    if (!image.isNull())
    {
        if (color.isValid()) { image.setColorSpace(color); }
        if (!key.isEmpty()) { image.setText(key, text); }
    }
    return image;
}
