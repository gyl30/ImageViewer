#include "image_pipeline.h"
#include "image_decode.h"
#include <QImageReader>
#include <QScopeGuard>
#include <algorithm>
#include <utility>

namespace
{
bool long_preview_size(QSize size, qint64 file_bytes)
{
    return use_band_reader(size) && size.width() <= 2048 && size.height() >= 8192 &&
           file_bytes > 0 && file_bytes <= 16 * 1024 * 1024;
}
}

image_header image_pipeline::inspect(QImageReader& reader, const QString& path, image_version version)
{
    const auto size = reader.size();
    const auto format = reader.format();
    if (version.bytes >= 0)
    {
        const auto known = cached_header(path, version);
        if (known.size == size && known.format == format) { return known; }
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

image_header image_pipeline::cached_header(const QString& path, image_version version) const
{
    QMutexLocker lock(&mutex_);
    const auto* known = headers_.object(path);
    return known && known->version == version ? *known : image_header{};
}

image_header image_pipeline::header(const QString& path, image_version version)
{
    auto result = cached_header(path, version);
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
    {
        QMutexLocker lock(&mutex_);
        if (prepared_) { bytes += prepared_->image.sizeInBytes(); }
    }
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
    prepared_.reset();
}

bool image_pipeline::can_prepare(QSize size, qint64 file_bytes)
{
    // 一次只保留一张 1/8 底图，RGBA 像素不超过 2 MiB。
    return long_preview_size(size, file_bytes) && size.width() >= 8 &&
           qint64{size.width() / 8} * (size.height() / 8) <= 512 * 1024;
}

void image_pipeline::prepare_selection(const QString& path, const std::function<bool()>& cancelled)
{
    if (cancelled()) { return; }
    image_file file(path, cancelled);
    const auto version = image_version::read(path);
    if (!file.open(QIODevice::ReadOnly)) { return; }
    QImageReader reader(&file);
    if (reader.format() != "jpeg") { return; }
    const auto size = reader.size();
    if (!can_prepare(size, version.bytes)) { return; }
    reader.setScaledSize(QSize(size.width() / 8, size.height() / 8));
    read_pixels(reader, file, version, purpose::selection);
}

QImage image_pipeline::read_pixels(QImageReader& reader, image_file& file, image_version version, purpose use,
                                   int* spectral_scan)
{
    const bool preview = use != purpose::thumbnail;
    const bool allow_fallback = use == purpose::thumbnail || use == purpose::preview;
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
        return allow_fallback ? reader.read() : QImage();
    }

    QMutexLocker lock(&mutex_);
    const auto matches = [&](const pixel_read& item)
    {
        return item.path == path && item.version == version && item.size == size && item.format == format;
    };
    if (preview && prepared_ && matches(*prepared_))
    {
        if (spectral_scan) { *spectral_scan = prepared_->spectral_scan; }
        if (use == purpose::selection) { return {}; }
        return std::exchange(prepared_, nullptr)->image;
    }
    for (auto pending : std::as_const(reads_))
    {
        if (!matches(*pending)) { continue; }
        while (!pending->done && !file.cancelled()) { pending->finished.wait(&mutex_, 10); }
        if (file.cancelled()) { return {}; }
        if (!pending->image.isNull())
        {
            if (spectral_scan) { *spectral_scan = pending->spectral_scan; }
            if (preview && use != purpose::selection && prepared_ == pending) { prepared_.reset(); }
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
        if (reads_.removeOne(pending) && use == purpose::selection && !pending->image.isNull() && !file.cancelled())
        {
            prepared_ = pending;
        }
        pending->done = true;
        pending->finished.wakeAll();
    });
    QImage image;
#ifdef IMAGEVIEWER_JPEG_BANDS
    // 预览与图库共用扫描索引。Qt 缩放尺寸向下取整，libjpeg 在边缘补齐像素。
    const auto original = reader.size();
    if (preview && format == "jpeg" && long_preview_size(original, version.bytes) &&
        reader.transformation() == QImageIOHandler::TransformationNone)
    {
        const auto layout = header(path, version).jpeg;
        if (layout && layout->sequential && layout->restart_interval && size == QSize(original.width() / 8, original.height() / 8))
        {
            const auto rows = jpeg_band_cache::overview(file, original, version, *layout);
            if (!rows.isNull()) { image = rows.scaled(size, Qt::IgnoreAspectRatio, Qt::SmoothTransformation); }
        }
        else if (layout && layout->spectral_scan &&
                 qint64{original.width()} * original.height() * 4 <= kMaxImageAllocMB * 1024LL * 1024)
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
    // 预读只允许分段解码，失败时不能退回整图分配。
    if (image.isNull() && allow_fallback && !file.cancelled()) { image = reader.read(); }
    if (spectral_scan) { *spectral_scan = pending->spectral_scan; }
    if (!file.cancelled()) { pending->image = image; }
    return image;
}
