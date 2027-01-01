#include "preview_controller.h"
#include "image_pipeline.h"
#include "file_size_text.h"
#include <QMovie>
#include <QtConcurrent>
#include "image_workers.h"

namespace
{
QString image_status(const preview_result& result);

void decode(QPromise<preview_result>& task, preview_result request, qsizetype budget, QSize viewport, QSize overview,
            const std::shared_ptr<image_pipeline>& pipeline)
{
    request.decode(viewport, budget, [&task]() { return task.isCanceled(); }, overview, pipeline.get());
    if (task.isCanceled()) { return; }
    if (!request.image.isNull() || request.mode == preview_result::playback::animated) { request.status = image_status(request); }
    task.addResult(std::move(request));
}
}

preview_controller::preview_controller(std::shared_ptr<image_pipeline> pipeline)
    : pipeline_(pipeline ? std::move(pipeline) : std::make_shared<image_pipeline>()) {}

bool preview_controller::uses_movie_pool(const preview_result& request)
{
    // 后缀只决定如何排队，播放与否由后台读取的实际格式和帧数决定。
    static const auto formats = QMovie::supportedFormats();
    return request.mode == preview_result::playback::detect && formats.contains(request.source.suffix().toLower().toLatin1());
}

QFuture<preview_result> preview_controller::load(preview_result request, QSize viewport, QSize overview)
{
    // PNG 预览需要整图解码。只用扫描时已缓存的尺寸，避免在界面线程读取文件。
    const auto header = pipeline_->cached_header(request.source.filePath(), request.version);
    if (header.format == "png" && header.pixel_bytes > 0)
    {
        const auto pixels = qint64{header.size.width()} * header.size.height();
        if (pixels <= kMaxImageAllocMB * 1024LL * 1024 / header.pixel_bytes)
        {
            reserve_detail(pixels * header.pixel_bytes);
        }
    }
    static const auto movie_pool = []()
    {
        auto pool = std::make_unique<QThreadPool>();
        pool->setMaxThreadCount(1);
        return pool;
    }();
    auto* pool = uses_movie_pool(request) ? movie_pool.get() : image_workers();
    return QtConcurrent::run(pool, decode, std::move(request), 0, viewport, overview, pipeline_);
}

QFuture<preview_result> preview_controller::prefetch(QString path, QSize viewport, QSize overview) const
{
    return QtConcurrent::run(image_workers(), [path = std::move(path), viewport, overview, pipeline = pipeline_](QPromise<preview_result>& task)
    {
        decode(task, preview_result(path), kPrefetchBytes, viewport, overview, pipeline);
    });
}

const preview_frame* preview_controller::find(const QString& path, QSize viewport)
{
    if (const auto* full = full_.find(path)) { return full; }
    const auto* reduced = reduced_.find(path);
    if (reduced && reduced->tile_source) { return reduced; }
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
    constexpr auto available = kWorkingBytes - kReducedBytes - kFullBytes - kPrefetchBytes;
    if (bytes > available) { full_.make_room(bytes - available); }
}

void preview_controller::release_idle(bool foreground, const QString& previous)
{
    constexpr qsizetype kIdleBytes = 16 * 1024 * 1024;
    constexpr qsizetype kBacktrackBytes = 8 * 1024 * 1024;
    if (foreground) { full_.make_room(kFullBytes - kIdleBytes); }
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

namespace
{
QString image_status(const preview_result& result)
{
    const auto& file_info = result.source;
    const auto& image_size = result.original_size;
    const auto& info = result.metadata;
    const auto source_size = result.source_size;
    const auto image_format = result.format.isEmpty() ? file_info.suffix().toUpper() : QString::fromLatin1(result.format).toUpper();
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
}
