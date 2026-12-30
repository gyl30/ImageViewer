#include "preview_controller.h"
#include "image_pipeline.h"
#include "file_size_text.h"
#include <QImageReader>
#include <QtConcurrent>

namespace
{
void decode(QPromise<preview_result>& task, preview_result request, qsizetype budget, QSize viewport, QSize overview,
            const std::shared_ptr<image_pipeline>& pipeline)
{
    request.decode(viewport, budget, [&task]() { return task.isCanceled(); }, overview, pipeline.get());
    if (task.isCanceled()) { return; }
    if (!request.image.isNull()) { request.status = preview_controller::image_status(request.source.filePath(), request.original_size); }
    task.addResult(std::move(request));
}
}

preview_controller::preview_controller(std::shared_ptr<image_pipeline> pipeline)
    : pipeline_(pipeline ? std::move(pipeline) : std::make_shared<image_pipeline>()) {}

QFuture<preview_result> preview_controller::load(preview_result request, QSize viewport, QSize overview) const
{
    return QtConcurrent::run(decode, std::move(request), 0, viewport, overview, pipeline_);
}

QFuture<preview_result> preview_controller::prefetch(QString path, QSize viewport, QSize overview) const
{
    return QtConcurrent::run([path = std::move(path), viewport, overview, pipeline = pipeline_](QPromise<preview_result>& task)
    {
        decode(task, preview_result(path), kPrefetchBytes, viewport, overview, pipeline);
    });
}

const preview_frame* preview_controller::find(const QString& path, QSize viewport)
{
    if (const auto* full = full_.find(path)) { return full; }
    const auto* reduced = reduced_.find(path);
    if (reduced && reduced->tile_correction) { return reduced; }
    if (!reduced || viewport.isEmpty()) { return nullptr; }
    // 窗口或查看模式变化后，不够清晰的分级帧不能代替重新解码。
    const auto required = QSizeF(reduced->original_size).scaled(viewport, Qt::KeepAspectRatio);
    const auto size = reduced->pixmap.size();
    return size.width() >= required.width() && size.height() >= required.height() ? reduced : nullptr;
}

void preview_controller::insert(const preview_frame& frame)
{
    if (frame.pixmap.size() == frame.original_size) { full_.insert_decoded(frame); }
    // 单帧过大时保留已有的较小档位，不挤掉其他图片。
    else if (frame.decoded_bytes <= kReducedBytes / 4) { reduced_.insert_decoded(frame); }
}

bool preview_controller::has_prefetch(const QString& path) const
{
    return prefetched_ && prefetched_->path == path;
}

std::optional<preview_frame> preview_controller::take_prefetch(const preview_result& request)
{
    if (!has_prefetch(request.source.filePath())) { return {}; }
    auto frame = std::exchange(prefetched_, std::nullopt);
    if (!(frame->version == request.version)) { return {}; }
    return frame;
}

void preview_controller::remember_prefetch(const preview_frame& frame, QSize viewport)
{
    prefetched_.reset();
    if (!find(frame.path, viewport)) { prefetched_ = frame; }
}

void preview_controller::reserve_detail(qsizetype bytes)
{
    full_.make_room(bytes + kPrefetchBytes);
}

void preview_controller::release_idle(bool foreground, const QString& previous)
{
    constexpr qsizetype kIdleBytes = 64 * 1024 * 1024;
    constexpr qsizetype kBacktrackBytes = 8 * 1024 * 1024;
    if (foreground) { full_.make_room(kCacheBytes - kReducedBytes - kIdleBytes); }
    else if (!previous.isEmpty())
    {
        prefetched_.reset();
        if (full_.keep_only(previous, kBacktrackBytes)) { reduced_.clear(); }
        else { reduced_.keep_only(previous, kBacktrackBytes); }
    }
    else { clear(); }
}

void preview_controller::clear()
{
    prefetched_.reset();
    full_.clear();
    reduced_.clear();
}

QString preview_controller::image_status(const QString& path, const QSize& image_size)
{
    QFileInfo file_info(path);
    QImageReader reader(path);
    QSize source_size = reader.size();
    QString image_format = QString::fromLatin1(reader.format()).toUpper();
    if (image_format.isEmpty())
    {
        image_format = file_info.suffix().toUpper();
    }

    capture_info info = read_capture_info(path);
    info.fill_missing(reader);
    const auto native = reader.transformation();
    if (native.testFlag(QImageIOHandler::TransformationRotate90) ||
        (native == QImageIOHandler::TransformationNone && info.orientation.m11() == 0))
    {
        source_size.transpose();
    }

    QStringList info_parts = {
        file_info.fileName(),
        image_format,
        QString("%1x%2").arg(image_size.width()).arg(image_size.height()),
        file_size_text(file_info.size())};

    if (!info.time.isEmpty())
    {
        info_parts.append(info.time);
    }

    if (!info.model.isEmpty())
    {
        if (!info.make.isEmpty() && !info.model.startsWith(info.make, Qt::CaseInsensitive))
        {
            info_parts.append(QString("%1 %2").arg(info.make, info.model));
        }
        else
        {
            info_parts.append(info.model);
        }
    }
    else if (!info.make.isEmpty())
    {
        info_parts.append(info.make);
    }

    if (source_size.isValid() && source_size != image_size)
    {
        const double estimated_mb =
            (static_cast<double>(source_size.width()) * source_size.height() * 4.0) / (1024.0 * 1024.0);
        if (estimated_mb > kMaxImageAllocMB)
        {
            info_parts.append(
                QString("原图 %1x%2，已按内存限制缩小加载")
                    .arg(source_size.width())
                    .arg(source_size.height()));
        }
    }

    return info_parts.join(" | ");
}
