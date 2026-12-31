#include "image_pipeline.h"
#include "image_decode.h"
#include <QImageReader>
#include <QScopeGuard>
#include <algorithm>

image_header image_pipeline::inspect(QImageReader& reader, const QString& path, image_version version)
{
    const auto size = reader.size();
    const auto format = reader.format();
    if (version.bytes >= 0)
    {
        QMutexLocker lock(&mutex_);
        const auto* known = headers_.object(path);
        if (known && known->version == version && known->size == size && known->format == format) { return *known; }
    }
    image_header result{version, size, format, read_orientation(reader, path)};
    result.can_clip = format == "jpeg" && reader.transformation() == QImageIOHandler::TransformationNone &&
                      reader.supportsOption(QImageIOHandler::ClipRect) && reader.supportsOption(QImageIOHandler::ScaledSize);
    if (format == "png" && reader.imageFormat() != QImage::Format_Invalid)
    {
        result.pixel_bytes = std::max(4, QImage::toPixelFormat(reader.imageFormat()).bitsPerPixel() / 8);
    }
    if (version.bytes >= 0 && !size.isEmpty())
    {
        QMutexLocker lock(&mutex_);
        headers_.insert(path, new image_header(result));
    }
    return result;
}

image_header image_pipeline::header(const QString& path, image_version version)
{
    image_header result;
    {
        QMutexLocker lock(&mutex_);
        const auto* known = headers_.object(path);
        if (known && known->version == version) { result = *known; }
    }
    QFile file(path);
    if (result.size.isEmpty())
    {
        if (!file.open(QIODevice::ReadOnly)) { return {}; }
        QImageReader reader(&file);
        result = inspect(reader, path, version);
    }
    // 扫描文件夹时无需检查每个 JPEG 的扫描段。
    if (result.format == "jpeg" && !result.jpeg)
    {
        if (file.isOpen() ? file.seek(0) : file.open(QIODevice::ReadOnly)) { result.jpeg = read_jpeg_layout(file); }
        QMutexLocker lock(&mutex_);
        auto* known = headers_.object(path);
        if (known && known->version == version) { known->jpeg = result.jpeg; }
    }
    return result;
}

qint64 image_pipeline::retained_bytes() const
{
    auto bytes = preview_bytes();
#ifdef IMAGEVIEWER_JPEG_BANDS
    bytes += bands.bytes() + spectral.bytes() + rows.bytes();
#endif
    return bytes;
}

void image_pipeline::clear()
{
    QMutexLocker lock(&mutex_);
#ifdef IMAGEVIEWER_JPEG_BANDS
    rows.clear();
    bands.clear();
    spectral.clear();
#endif
    headers_.clear();
    reads_.clear();
}

QImage image_pipeline::read_pixels(QImageReader& reader, image_file& file, image_version version, bool preview,
                                   int* spectral_scan)
{
    const auto format = reader.format();
    const auto size = reader.scaledSize().isEmpty() ? reader.size() : reader.scaledSize();
    const auto path = file.fileName();
    const qint64 bytes = preview && !size.isEmpty() ?
        qint64{size.width()} * size.height() * std::max(4, QImage::toPixelFormat(reader.imageFormat()).bitsPerPixel() / 8) : 0;
    if (bytes) { preview_bytes_ += bytes; }
    const auto release = qScopeGuard([&]() { if (bytes) { preview_bytes_ -= bytes; } });
    if (version.bytes < 0 || !reader.clipRect().isEmpty() || !reader.scaledClipRect().isEmpty() ||
        (format != "jpeg" && format != "png" && format != "bmp"))
    {
        return reader.read();
    }

    QMutexLocker lock(&mutex_);
    for (auto pending : std::as_const(reads_))
    {
        if (pending->path != path || !(pending->version == version) || pending->size != size || pending->format != format) { continue; }
        while (!pending->done && !file.cancelled()) { pending->finished.wait(&mutex_, 10); }
        if (file.cancelled()) { return {}; }
        if (!pending->image.isNull())
        {
            if (spectral_scan) { *spectral_scan = pending->spectral_scan; }
            return pending->image;
        }
        // 首个请求已取消或失败，其他请求仍有自己的文件和取消标记。
        break;
    }
    auto pending = std::make_shared<pixel_read>();
    pending->path = path;
    pending->version = version;
    pending->size = size;
    pending->format = format;
    reads_.append(pending);
    lock.unlock();
    const auto complete = qScopeGuard([&]()
    {
        lock.relock();
        reads_.removeOne(pending);
        pending->done = true;
        pending->finished.wakeAll();
    });
    QImage image;
#ifdef IMAGEVIEWER_JPEG_BANDS
    // 预览与图库共用扫描索引。Qt 缩放尺寸向下取整，libjpeg 在边缘补齐像素。
    const auto original = reader.size();
    if (preview && format == "jpeg" && use_band_reader(original) && original.width() <= 2048 &&
        original.height() >= 8192 && version.bytes <= 16 * 1024 * 1024 &&
        qint64{original.width()} * original.height() * 4 <= kMaxImageAllocMB * 1024LL * 1024 &&
        reader.transformation() == QImageIOHandler::TransformationNone)
    {
        const auto layout = header(path, version).jpeg;
        if (layout && layout->spectral_scan)
        {
            const load_task task{0, path, size, 0, original, QRect(QPoint(), original)};
            const auto rows = spectral.read(file, task, version, layout->spectral_scan);
            if (!rows.isNull())
            {
                image = rows.scaled(size, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
                if (!image.isNull()) { pending->spectral_scan = layout->spectral_scan; }
            }
        }
    }
#endif
    if (image.isNull() && !file.cancelled()) { image = reader.read(); }
    if (spectral_scan) { *spectral_scan = pending->spectral_scan; }
    if (!file.cancelled()) { pending->image = image; }
    return image;
}
