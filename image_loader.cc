#include <cmath>
#include <algorithm>
#include <QCryptographicHash>
#include <QFile>
#include <QFileInfo>
#include <QMetaObject>
#include <QImageReader>
#include <QStandardPaths>
#include <QThread>
#include "image_loader.h"
#include "capture_info.h"
#include "image_decode.h"
#ifdef IMAGEVIEWER_USE_LIBDEFLATE
#include "png_thumbnail.h"
#endif
#ifdef __GLIBC__
#include <malloc.h>
#endif

namespace
{
constexpr int kMaxParallelDecodes = 4;
// 普通任务合计最多 96 MiB，另允许一张超大图。可用内存不足时两者共用缩减后的额度。
constexpr qint64 kExclusiveDecodeBytes = 64 * 1024 * 1024;
constexpr qint64 kDecodeBudgetBytes = 96 * 1024 * 1024;
constexpr quint64 kPngThumbnailBytes = 32 * 1024 * 1024;

qint64 decode_budget()
{
#ifdef Q_OS_LINUX
    QFile info("/proc/meminfo");
    if (info.open(QIODevice::ReadOnly))
    {
        for (const auto& line : info.read(4096).split('\n'))
        {
            if (!line.startsWith("MemAvailable:")) { continue; }
            const auto kib = line.simplified().split(' ').value(1).toLongLong();
            if (kib > 0) { return std::min(kDecodeBudgetBytes + kExclusiveDecodeBytes, kib * 1024 / 8); }
        }
    }
#endif
    return kDecodeBudgetBytes;
}

// 固定 mmap 阈值，避免各解码线程的 arena 滞留大块像素内存。
// 该设置对整个进程生效，因此只执行一次，并以用户通过环境变量指定的阈值为准。
void limit_arena_retention()
{
#ifdef __GLIBC__
    static const bool configured = []()
    {
        constexpr int kMmapThresholdBytes = 1024 * 1024;
        if (qEnvironmentVariableIsSet("MALLOC_MMAP_THRESHOLD_")) { return false; }
        for (const auto& tunable : qgetenv("GLIBC_TUNABLES").split(':'))
        {
            if (tunable.startsWith("glibc.malloc.mmap_threshold=")) { return false; }
        }
        return mallopt(M_MMAP_THRESHOLD, kMmapThresholdBytes) == 1;
    }();
    Q_UNUSED(configured);
#endif
}

QString thumbnail_directory()
{
#ifdef Q_OS_WIN
    return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/gyl30/imageviewer-rs/cache/thumbnails";
#elif defined(Q_OS_MACOS)
    return QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/io.github.gyl30.imageviewer-rs/thumbnails";
#else
    return QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/imageviewer-rs/thumbnails";
#endif
}

QByteArray thumbnail_format(QFile& file)
{
    const auto header = file.peek(8);
    if (header == QByteArrayLiteral("\x89PNG\r\n\x1a\n")) { return "png"; }
    if (header.startsWith("\xff\xd8")) { return "jpeg"; }
    return {};
}

QImage to_display_format(const QImage& image)
{
    if (image.isNull()) { return {}; }
    return image.convertToFormat(image.hasAlphaChannel() ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB32);
}

QImage read_thumbnail(const QString& path, const QSize& target)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) { return {}; }
    const auto format = thumbnail_format(file);
    if (format.isEmpty()) { return {}; }
    QImageReader reader(&file, format);
    reader.setAutoDetectImageFormat(false);
    const QSize size = reader.size();
    if (size.isEmpty() || size.width() > target.width() || size.height() > target.height() ||
        qint64{size.width()} * size.height() > kThumbnailCacheMiB * 1024 * 1024 / 4)
    {
        return {};
    }
    return to_display_format(reader.read());
}

// 先比较再相乘，极端尺寸不会溢出；达到独占门槛的一律按门槛计。
qint64 bounded_decode_bytes(const QSize& size, qint64 bytes_per_pixel)
{
    const qint64 pixels = qint64{size.width()} * size.height();
    return pixels >= kExclusiveDecodeBytes / bytes_per_pixel ? kExclusiveDecodeBytes : pixels * bytes_per_pixel;
}

// 估算解码期间的像素内存。无法可靠估算时按独占门槛处理，这类图片彼此不会同时解码。
qint64 estimate_decode_bytes(const load_task& task)
{
    QImageReader reader(task.path);
    const QSize size = reader.size();
    if (size.isEmpty()) { return kExclusiveDecodeBytes; }
    const auto format = reader.format();
    if (format == "png")
    {
        const auto pixel_format = reader.imageFormat();
        if (pixel_format == QImage::Format_Invalid) { return kExclusiveDecodeBytes; }
        return bounded_decode_bytes(size, std::max(4, QImage::toPixelFormat(pixel_format).bitsPerPixel() / 8));
    }
    if (format != "jpeg" || task.target_size.isEmpty()) { return kExclusiveDecodeBytes; }
    QSize target = task.target_size;
    if (reader.transformation().testFlag(QImageIOHandler::TransformationRotate90)) { target.transpose(); }
    const QSize decoded = reduced_jpeg_size(size, QSizeF(size).scaled(target, Qt::KeepAspectRatio));
    const qint64 output = bounded_decode_bytes(decoded, 4);
    auto* device = reader.device();
    if (device->seek(0) && is_streaming_jpeg(*device)) { return output; }
    // 渐进 JPEG 会缓存全图系数，每像素最多 3 个 16 位分量。
    return std::min(kExclusiveDecodeBytes, output + bounded_decode_bytes(size, 6));
}

QImage decode_thumbnail(QImageReader& reader, const load_task& task, const std::atomic_bool& interrupted, qint64& read_ns)
{
    reader.setAutoTransform(true);

    const QSize source_size = reader.size();
    if (!fits_decode_budget(reader, source_size))
    {
        return {};
    }
    const auto orientation = read_orientation(reader, task.path);
    const bool supports_scaled_size = reader.supportsOption(QImageIOHandler::ScaledSize);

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

#ifdef Q_OS_LINUX
    const bool png = reader.format() == "png";
#endif
    QImage image;
    QElapsedTimer read;
    read.start();
#ifdef IMAGEVIEWER_USE_LIBDEFLATE
    // 需要旋转时先还原整图，保持先旋转后缩放的取样顺序。
    if (png) { image = read_png_thumbnail(reader, orientation.correction.isIdentity() ? task.target_size : QSize(), kPngThumbnailBytes, interrupted); }
#endif
    if (interrupted) { return {}; }
    if (image.isNull()) { image = reader.read(); }
    read_ns = read.nsecsElapsed();
    if (interrupted) { return {}; }
    image = image.transformed(orientation.correction);
    if (!image.isNull() && !task.target_size.isEmpty() &&
        (image.width() > task.target_size.width() || image.height() > task.target_size.height()))
    {
        // 原地预乘可省去整图副本，但缩到一半或更大时会改变 Qt 的插值结果。
        const auto size = image.size().scaled(task.target_size, Qt::KeepAspectRatio).expandedTo(QSize(1, 1));
        if (2LL * size.width() < image.width() && 2LL * size.height() < image.height())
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
}

image_loader::image_loader(QObject* parent) : QObject(parent), decode_pool_(this), disk_cache_dir_(thumbnail_directory()), disk_cache_(disk_cache_dir_), abort_(false)
{
    limit_arena_retention();
    probe_pool_.setMaxThreadCount(2);
    retry_writes_.setInterval(16);
    connect(&retry_writes_, &QTimer::timeout, this, &image_loader::flush_writes);
    decode_pool_.setMaxThreadCount(std::clamp(QThread::idealThreadCount(), 1, kMaxParallelDecodes));
    cache_.setMaxCost(kThumbnailCacheMiB * 1024 * 1024);
    QMetaObject::invokeMethod(this, [this]() { disk_cache_.trim_later(); }, Qt::QueuedConnection);
}

image_loader::~image_loader()
{
    stop();
    probe_pool_.waitForDone();
    decode_pool_.waitForDone();
}

void image_loader::stop()
{
    abort_ = true;
    clear_all();
}

QString image_loader::disk_cache_path(const load_task& task, image_version version) const
{
    const QString path = QFileInfo(task.path).absoluteFilePath();
    if (version.bytes < 0) { return {}; }
    const QString seed = QString("thumb-v7|%1|%2|%3|%4|%5|%6")
                             .arg(task.target_size.width())
                             .arg(task.target_size.height())
                             .arg(version.bytes)
                             .arg(version.seconds)
                             .arg(version.nanos)
                             .arg(path);
    const QByteArray hash = QCryptographicHash::hash(seed.toUtf8(), QCryptographicHash::Sha256).toHex();
    return disk_cache_dir_ + "/" + QString::fromLatin1(hash) + ".thumb";
}

void image_loader::request_thumbnails(const QList<load_task>& tasks)
{
    QMutexLocker locker(&mutex_);
    for (const auto& task : tasks)
    {
        if (task_queue_.size() >= kMaxThumbnailTasks)
        {
            break;
        }
        task_queue_.append(decode_job{task, {}, {}});
        task_queue_.last().waiting.start();
    }

    if (!task_queue_.isEmpty() && !abort_) { schedule_load(); }
}

void image_loader::cancel_thumbnails(const QList<QString>& paths)
{
    QMutexLocker locker(&mutex_);
    task_queue_.removeIf([&paths](const decode_job& job) { return paths.contains(job.task.path); });
    // 短距离回滚仍可复用小图。整批移出视口或遇到超大图时，提前停止读取。
    for (auto& job : decoding_)
    {
        if (!paths.contains(job.task.path)) { continue; }
        job.cancelled = true;
        if (job.interrupted && (paths.size() >= kMaxParallelDecodes || job.cost >= kExclusiveDecodeBytes))
        {
            *job.interrupted = true;
        }
    }
    // 队首可能正在等待预算，换成新的队首后需要重新尝试。
    if (!task_queue_.isEmpty() && !abort_) { schedule_load(); }
}

void image_loader::prioritize_thumbnails(const QList<quint64>& ids)
{
    QMutexLocker locker(&mutex_);
    const auto rank = [&ids](quint64 id)
    {
        const qsizetype index = ids.indexOf(id);
        return index < 0 ? ids.size() : index;
    };
    std::sort(task_queue_.begin(), task_queue_.end(), [&](const decode_job& left, const decode_job& right)
    {
        return rank(left.task.id) < rank(right.task.id);
    });
    if (!task_queue_.isEmpty() && !abort_) { schedule_load(); }
}

void image_loader::clear_all()
{
    QMutexLocker locker(&mutex_);
    task_queue_.clear();
    for (auto& job : decoding_)
    {
        job.cancelled = true;
        if (job.interrupted) { *job.interrupted = true; }
    }
}

void image_loader::clear_cache()
{
    {
        QMutexLocker locker(&mutex_);
        cache_.clear();
        // 在途解码仍会交付给请求者，但不再写入清空后的缓存。
        ++cache_generation_;
    }

    pending_writes_.clear();
    retry_writes_.stop();
    disk_cache_.clear();
    release_free_memory();
}

void image_loader::schedule_load()
{
    is_loading_ = true;
    if (load_scheduled_) { return; }
    load_scheduled_ = true;
    QMetaObject::invokeMethod(this, &image_loader::load_next, Qt::QueuedConnection);
}

bool image_loader::has_decode_budget(qint64 cost) const
{
    if (decoding_.size() >= decode_pool_.maxThreadCount()) { return false; }
    if (decoding_.isEmpty()) { return true; }
    qint64 regular = cost < kExclusiveDecodeBytes ? cost : 0;
    int oversized = cost >= kExclusiveDecodeBytes;
    for (const auto& job : decoding_)
    {
        if (job.cost >= kExclusiveDecodeBytes) { ++oversized; }
        else { regular += job.cost; }
    }
    return oversized <= 1 && regular <= kDecodeBudgetBytes &&
           regular + oversized * kExclusiveDecodeBytes <= decode_budget_;
}

void image_loader::load_next()
{
    if (!budget_age_.isValid() || budget_age_.elapsed() >= 1000)
    {
        decode_budget_ = decode_budget();
        budget_age_.start();
    }
    QMutexLocker locker(&mutex_);
    load_scheduled_ = false;
    if (abort_ || task_queue_.isEmpty())
    {
        is_loading_ = !decoding_.isEmpty();
        return;
    }

    // 只向后看一组并发任务。限制同一任务被越过的次数，避免大图一直等待。
    const auto last = task_queue_.first().bypasses < kMaxParallelDecodes ? kMaxParallelDecodes : 0;
    const int count = std::min<int>(last + 1, task_queue_.size());
    for (int i = 0; i < count && probing_ < probe_pool_.maxThreadCount(); ++i)
    {
        auto& job = task_queue_[i];
        if (!job.probe || job.cache_generation != cache_generation_) { start_probe(job); }
    }
    for (int i = 0; i < count; ++i)
    {
        auto job = task_queue_.at(i);
        if (!job.ready || job.cache_generation != cache_generation_) { return; }
        const auto& task = job.task;
        locker.unlock();
        const auto version = image_version::read(task.path);
        locker.relock();
        if (abort_ || i >= task_queue_.size() || task_queue_.at(i).probe != job.probe)
        {
            schedule_load();
            return;
        }
        const auto* cached = cache_.object(job.cache_key);
        if (!(version == job.version) || (!cached && job.source != thumbnail_source::failed))
        {
            task_queue_[i].probe = 0;
            task_queue_[i].ready = false;
            schedule_load();
            return;
        }
        const bool decode = !cached && !job.cache_key.isEmpty();
        if (decode && (decoding_.contains(job.cache_key) || !has_decode_budget(job.cost)))
        {
            if (decoding_.size() >= decode_pool_.maxThreadCount()) { return; }
            continue;
        }
        const QImage image = cached ? *cached : QImage();
        if (cached && job.source != thumbnail_source::disk) { job.source = thumbnail_source::memory; }
        job.queue_ns += job.waiting.nsecsElapsed();
        if (i > 0) { ++task_queue_.first().bypasses; }
        task_queue_.removeAt(i);
        if (decode)
        {
            job.interrupted = std::make_shared<std::atomic_bool>(false);
            decoding_.insert(job.cache_key, job);
        }
        schedule_load();
        locker.unlock();

        emit stage_sample(QStringLiteral("queue_wait"), job.queue_ns);
        emit thumbnail_started(task.id, task.session_id);
        if (decode) { start_decode(job); }
        else { emit thumbnail_loaded(task.id, task.path, image, task.session_id, job.source, image.isNull() ? image_version{} : job.version); }
        return;
    }
}

void image_loader::start_probe(decode_job& pending)
{
    pending.probe = ++next_probe_;
    pending.cache_generation = cache_generation_;
    pending.ready = false;
    ++probing_;
    probe_pool_.start([this, job = pending]() mutable
    {
        job.queue_ns += job.waiting.nsecsElapsed();
        job.version = image_version::read(job.task.path);
        job.cache_key = disk_cache_path(job.task, job.version);
        job.source = thumbnail_source::failed;
        QImage disk_image;
        if (!job.cache_key.isEmpty() && !abort_)
        {
            QMutexLocker locker(&mutex_);
            const bool cached = cache_.contains(job.cache_key);
            locker.unlock();
            if (cached) { job.source = thumbnail_source::memory; }
            else
            {
                QElapsedTimer timer;
                timer.start();
                disk_image = read_thumbnail(job.cache_key, job.task.target_size);
                emit stage_sample(QStringLiteral("disk_lookup"), timer.nsecsElapsed());
                if (disk_image.isNull())
                {
                    timer.start();
                    job.cost = estimate_decode_bytes(job.task);
                    emit stage_sample(QStringLiteral("header_probe"), timer.nsecsElapsed());
                }
                else { job.source = thumbnail_source::disk; }
            }
        }
        job.waiting.start();
        QMetaObject::invokeMethod(this, [this, job, disk_image]() { finish_probe(job, disk_image); }, Qt::QueuedConnection);
    });
}

void image_loader::finish_probe(const decode_job& job, const QImage& disk_image)
{
    QMutexLocker locker(&mutex_);
    --probing_;
    schedule_load();
    if (abort_ || job.cache_generation != cache_generation_) { return; }
    for (auto& pending : task_queue_)
    {
        if (pending.probe != job.probe) { continue; }
        if (!disk_image.isNull() && !cache_.contains(job.cache_key))
        {
            cache_.insert(job.cache_key, new QImage(disk_image), disk_image.sizeInBytes());
        }
        const int bypasses = pending.bypasses;
        pending = job;
        pending.bypasses = bypasses;
        pending.ready = true;
        return;
    }
}

void image_loader::start_decode(const decode_job& job)
{
    decode_pool_.start([this, task = job.task, key = job.cache_key, interrupted = job.interrupted]()
    {
        QElapsedTimer timer;
        timer.start();
        QImage image;
        bool jpeg = false;
        image_file file(task.path, [&interrupted]() { return interrupted->load(); });
        if (!*interrupted && file.open(QIODevice::ReadOnly))
        {
            QImageReader reader(&file);
            const auto format = reader.format();
            jpeg = format == "jpeg" || format == "jpg";
            // 16 位结果在交付前转换，减少等待期间占用的内存。
            qint64 read_ns = 0;
            image = to_display_format(decode_thumbnail(reader, task, *interrupted, read_ns));
            const auto total = timer.nsecsElapsed();
            emit stage_sample(QStringLiteral("pixel_read"), read_ns);
            emit stage_sample(QStringLiteral("decode_other"), total - read_ns);
        }
        if (*interrupted) { emit stage_sample(QStringLiteral("interrupted_work"), timer.nsecsElapsed()); }
        QMetaObject::invokeMethod(this, [this, key, image, jpeg]() { finish_decode(key, image, jpeg); }, Qt::QueuedConnection);
    });
}

void image_loader::finish_decode(const QString& cache_key, const QImage& image, bool jpeg)
{
    QMutexLocker locker(&mutex_);
    const auto job = decoding_.take(cache_key);
    schedule_load();
    locker.unlock();

    if (job.interrupted && *job.interrupted) { return; }
    const bool valid = !image.isNull() && image_version::read(job.task.path) == job.version;
    if (valid && job.cache_generation == cache_generation_)
    {
        locker.relock();
        cache_.insert(cache_key, new QImage(image), image.sizeInBytes());
        locker.unlock();
    }
    // 停止后未执行的解码没有结果，不能当作失败交付。
    if (job.cancelled || abort_) { return; }
    if (!valid)
    {
        emit thumbnail_loaded(job.task.id, job.task.path, QImage(), job.task.session_id, thumbnail_source::failed);
        return;
    }
    emit thumbnail_loaded(job.task.id, job.task.path, image, job.task.session_id, thumbnail_source::decoded, job.version);
    // 交付期间也可能清空缓存，写盘前重新确认。
    if (job.cache_generation == cache_generation_)
    {
        QElapsedTimer timer;
        timer.start();
        const bool opaque_jpeg = jpeg && !image.hasAlphaChannel();
        if (!disk_cache_.try_store(cache_key, image, opaque_jpeg))
        {
            // 只保留键。内存缓存已淘汰的图片不再占用待写预算。
            if (pending_writes_.size() >= kMaxThumbnailTasks) { pending_writes_.removeFirst(); }
            pending_writes_.append({cache_key, opaque_jpeg});
            if (!retry_writes_.isActive()) { retry_writes_.start(); }
        }
        emit stage_sample(QStringLiteral("write_submit"), timer.nsecsElapsed());
    }
}

void image_loader::flush_writes()
{
    while (!pending_writes_.isEmpty() && !abort_)
    {
        const auto& [key, jpeg] = pending_writes_.first();
        QMutexLocker locker(&mutex_);
        const auto* cached = cache_.object(key);
        const QImage image = cached ? *cached : QImage();
        locker.unlock();
        if (!image.isNull() && !disk_cache_.try_store(key, image, jpeg)) { return; }
        pending_writes_.removeFirst();
    }
    retry_writes_.stop();
}
