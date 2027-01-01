#include "thumbnail_decode.h"
#include "image_decode.h"
#include <QImageReader>
#include <cmath>
#ifdef IMAGEVIEWER_USE_LIBDEFLATE
#include "png_thumbnail.h"
#endif

namespace
{
// 先比较再相乘，极端尺寸不会溢出；达到独占门槛的一律按门槛计。
qint64 bounded_decode_bytes(const QSize& size, qint64 bytes_per_pixel)
{
    const qint64 pixels = qint64{size.width()} * size.height();
    return pixels >= kExclusiveDecodeBytes / bytes_per_pixel ? kExclusiveDecodeBytes : pixels * bytes_per_pixel;
}
}

bool supports_band(const load_task& task, const image_header& header)
{
    if (!header.jpeg || task.target_size.isEmpty() || task.clip.top() % 16 != 0) { return false; }
    const bool progressive = use_band_reader(header.size) && header.jpeg->progressive &&
                             header.version.bytes <= 16 * 1024 * 1024;
    // 顺序 JPEG 只为请求的行分配像素，渐进图还需限制整幅系数的规模。
    const auto extent = header.jpeg->sequential ? task.clip.size() : header.size;
    return header.can_clip && (header.jpeg->sequential || progressive) && header.size == task.original_size &&
           task.clip.width() == header.size.width() && QRect(QPoint(), header.size).contains(task.clip) &&
           qint64{extent.width()} * extent.height() <= kMaxImageAllocMB * 1024LL * 1024 / 4;
}

qint64 estimate_stream_bytes(const load_task& task, const image_header& header)
{
#ifdef IMAGEVIEWER_JPEG_BANDS
    if (!task.clip.isEmpty() && header.jpeg && header.jpeg->spectral_scan && header.size.width() <= 2048)
    {
        const auto pixels = reduced_jpeg_size(task.clip.size(), QSizeF(task.clip.size()).scaled(task.target_size, Qt::KeepAspectRatio));
        return 2 * 1024 * 1024 + bounded_decode_bytes(pixels, 4);
    }
#endif
#ifdef IMAGEVIEWER_USE_LIBDEFLATE
    if (header.format == "png" && header.pixel_bytes == 8 && header.orientation.correction.isIdentity())
    {
        return png_stream_bytes(header.size, task.target_size, header.version.bytes);
    }
#else
    Q_UNUSED(task);
    Q_UNUSED(header);
#endif
    return 0;
}

// 无法估算的图片独占大图解码通道。
qint64 estimate_decode_bytes(const load_task& task, const image_header& header)
{
    const auto size = task.clip.isEmpty() ? header.size : task.clip.size();
    if (size.isEmpty()) { return kExclusiveDecodeBytes; }
    if (header.pixel_bytes > 0) { return bounded_decode_bytes(size, header.pixel_bytes); }
    if (header.format != "jpeg" || task.target_size.isEmpty()) { return kExclusiveDecodeBytes; }
    QSize target = task.target_size;
    if (header.orientation.swaps_axes) { target.transpose(); }
    const QSize decoded = reduced_jpeg_size(size, QSizeF(size).scaled(target, Qt::KeepAspectRatio));
    const qint64 output = bounded_decode_bytes(decoded, 4);
    if (!header.jpeg) { return kExclusiveDecodeBytes; }
    if (header.jpeg->sequential) { return output; }
    auto extent = header.size;
    if (!task.clip.isEmpty()) { extent.setHeight(std::min(extent.height(), task.clip.bottom() + 17)); }
    const auto& layout = *header.jpeg;
    qint64 bytes = layout.coefficient_bytes(extent);
    if (task.clip.top() >= 64 && layout.block_height > 0)
    {
        const int skipped = (task.clip.top() / layout.block_height - 2) * layout.block_height;
        bytes -= layout.coefficient_bytes({extent.width(), skipped}) / 16 * 15;
    }
    return std::min(kExclusiveDecodeBytes, output + bytes);
}

QImage decode_thumbnail(image_pipeline& pipeline, QImageReader& reader, image_file& file, const load_task& task,
                        image_version version, thumbnail_pass pass, const std::atomic_bool& interrupted, thumbnail_timing& timing,
                        const std::function<void(const QImage&)>& preview)
{
#ifndef IMAGEVIEWER_JPEG_BANDS
    Q_UNUSED(preview);
#endif
    reader.setAutoTransform(true);

    if (!fits_decode_budget(reader, reader.size()))
    {
        return {};
    }
    const auto header = pipeline.inspect(reader, task.path, version);
    if (pass == thumbnail_pass::stream &&
        (version.bytes != file.size() || header.format != (task.clip.isEmpty() ? "png" : "jpeg"))) { return {}; }
    const auto orientation = header.orientation;
    QSize source_size = header.size;
    if (!task.clip.isEmpty())
    {
        if (!header.can_clip || header.size != task.original_size) { return {}; }
        source_size = task.clip.size();
        reader.setClipRect(task.clip);
    }
    // 部分 Qt PNG 插件会先对未预乘的颜色插值，透明边缘与 QImage::scaled 不同。
    const bool supports_scaled_size = header.format != "png" && reader.supportsOption(QImageIOHandler::ScaledSize);

    if (source_size.isValid())
    {
        const double estimated_mb =
            (static_cast<double>(source_size.width()) * source_size.height() * 4.0) / (1024.0 * 1024.0);
        const bool exceeds_allocation_limit = estimated_mb > kMaxImageAllocMB;

        if (supports_scaled_size && !task.target_size.isEmpty())
        {
            QSize scaled_size = task.target_size;
            if (orientation.swaps_axes)
            {
                scaled_size.transpose();
            }
            scaled_size = source_size.scaled(scaled_size, Qt::KeepAspectRatio).expandedTo(QSize(1, 1)).boundedTo(source_size);
            if (exceeds_allocation_limit)
            {
                const double scale_factor = std::sqrt(kMaxImageAllocMB / estimated_mb);
                const QSize safe_size = (source_size * scale_factor).expandedTo(QSize(1, 1));
                scaled_size = scaled_size.boundedTo(safe_size).expandedTo(QSize(1, 1));
            }
            reader.setScaledSize(scaled_size);
        }
        else if (exceeds_allocation_limit)
        {
            return {};
        }
    }

#if defined(Q_OS_LINUX) || defined(IMAGEVIEWER_USE_LIBDEFLATE)
    const bool png = reader.format() == "png";
#endif
    QImage image;
    QElapsedTimer read;
    read.start();
#ifdef IMAGEVIEWER_JPEG_BANDS
    if (!task.clip.isEmpty() && use_band_reader(header.size) && version.bytes <= 16 * 1024 * 1024)
    {
        const auto layout = header.jpeg ? header.jpeg : pipeline.header(task.path, version).jpeg;
        if (layout && (layout->sequential || layout->progressive))
        {
            image = pipeline.rows.read(task, version, [&](const load_task& part)
            {
                if (pass != thumbnail_pass::stream) { return pipeline.bands.read(file, part, version, *layout); }
                return pipeline.spectral.read(file, part, version, layout->spectral_scan,
                                              part.clip == task.clip ? preview : nullptr);
            });
            if (!image.isNull() && !interrupted)
            {
                timing.read_ns = read.nsecsElapsed();
                timing.after_read.start();
                return image.scaled(reader.scaledSize(), Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
            }
        }
    }
#endif
#ifdef IMAGEVIEWER_USE_LIBDEFLATE
    // 需要旋转时先还原整图，保持先旋转后缩放的取样顺序。
    if (png && pass != thumbnail_pass::retry)
    {
        const auto target = orientation.correction.isIdentity() ? task.target_size : QSize();
        image = read_png_thumbnail(reader, target, pass == thumbnail_pass::stream, interrupted);
    }
#endif
    if (!interrupted && image.isNull() && pass != thumbnail_pass::stream)
    {
        image = pipeline.read_pixels(reader, file, version, image_pipeline::purpose::thumbnail);
    }
    timing.read_ns = read.nsecsElapsed();
    timing.after_read.start();
    if (interrupted) { return {}; }
    image = image.transformed(orientation.correction);
    if (!image.isNull() && !task.target_size.isEmpty() &&
        (image.width() > task.target_size.width() || image.height() > task.target_size.height()))
    {
        // 原地预乘可省去整图副本，但缩到一半或更大时会改变 Qt 的插值结果。
        const auto size = image.size().scaled(task.target_size, Qt::KeepAspectRatio).expandedTo(QSize(1, 1));
        if (QT_VERSION >= QT_VERSION_CHECK(6, 5, 0) && 2LL * size.width() < image.width() && 2LL * size.height() < image.height())
        {
            if (image.format() == QImage::Format_ARGB32) { image.convertTo(QImage::Format_ARGB32_Premultiplied); }
            else if (image.format() == QImage::Format_RGBA64) { image.convertTo(QImage::Format_RGBA64_Premultiplied); }
        }
        auto thumbnail = image.scaled(task.target_size, Qt::KeepAspectRatio, Qt::SmoothTransformation);
#ifdef Q_OS_LINUX
        if (png) { discard_decoded_pixels(std::move(image)); }
#endif
        return thumbnail;
    }
    return image;
}
