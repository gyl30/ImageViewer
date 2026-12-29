#include "png_thumbnail.h"
#include "discard_pages.h"

#include <QColorSpace>
#include <QImageReader>
#include <QIODevice>
#include <QScopeGuard>
#include <QtEndian>
#include <cstring>
#include <libdeflate.h>
#include <memory>
#include <new>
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
}

QImage read_png_thumbnail(QImageReader& reader, qsizetype pixel_budget)
{
    const auto size = reader.size();
    auto* device = reader.device();
    if (!device || device->isSequential() || size.width() < 8 || size.height() < 8) { return {}; }
    const auto pixels = qint64{size.width()} * size.height();
    if (pixels > pixel_budget / 8 || pixel_budget - 8 * pixels < size.height() + 8LL * size.width()) { return {}; }
    if (reader.transformation() != QImageIOHandler::TransformationNone ||
        reader.imageFormat() != QImage::Format_RGBA64) { return {}; }
    const auto length = device->size();
    if (length < 57 || length > 2 * pixels) { return {}; }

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

    auto image = read_pixels({compressed, compressed_size}, size);
    if (!image.isNull())
    {
        if (color.isValid()) { image.setColorSpace(color); }
        if (!key.isEmpty()) { image.setText(key, text); }
    }
    return image;
}
