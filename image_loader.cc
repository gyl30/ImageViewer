#include "image_pipeline.h"
#include <utility>
#ifdef Q_OS_LINUX
#include <time.h>
#endif
#include <algorithm>
#include <QCryptographicHash>
#include <QFile>
#include <QFileInfo>
#include <QMetaObject>
#include <QImageReader>
#include <QStandardPaths>
#include <QThread>
#include "image_loader.h"
#include "image_decode.h"
#ifdef __GLIBC__
#include <malloc.h>
#endif

namespace
{
constexpr int kMaxParallelDecodes = 4;
// 普通并发任务合计最多 36 MiB，另允许一张超大图。可用内存不足时两者共用缩减后的额度。
constexpr qint64 kDecodeBudgetBytes = 36 * 1024 * 1024;
qint64 thread_cpu_ns()
{
#ifdef Q_OS_LINUX
    timespec time{};
    if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &time) == 0) { return time.tv_sec * 1000000000LL + time.tv_nsec; }
#endif
    return -1;
}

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
    return kDecodeBudgetBytes + kExclusiveDecodeBytes;
}

// 固定 mmap 阈值，避免各解码线程的 arena 滞留大块像素内存。
// 该设置对整个进程生效，因此只执行一次，并以用户通过环境变量指定的阈值为准。
void limit_arena_retention()
{
#ifdef __GLIBC__
    static const bool configured = []()
    {
        constexpr int kMmapThresholdBytes = 256 * 1024;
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

// 只有原生采样网格上的分段可以直接拼接；平滑缩放后的像素受所在区间影响。
bool lossless_band(const load_task& task)
{
    const auto clip = task.clip;
    if (clip.isEmpty() || !use_band_reader(task.original_size) || task.target_size.isEmpty()) { return false; }
    const int width = task.target_size.width();
    const int divisor = jpeg_divisor(task.original_size.width(), width);
    return qint64(width) * divisor == task.original_size.width() && clip.top() % divisor == 0 &&
           clip.height() % divisor == 0 && clip.height() / divisor <= task.target_size.height() &&
           qint64(width) * (clip.height() / divisor) <= 1024 * 1024;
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
}

image_loader::image_loader(QObject* parent, std::shared_ptr<image_pipeline> pipeline)
    : QObject(parent), pipeline_(pipeline ? std::move(pipeline) : std::make_shared<image_pipeline>()),
      decode_pool_(this), disk_cache_dir_(thumbnail_directory()), disk_cache_(disk_cache_dir_), abort_(false)
{
    limit_arena_retention();
    probe_pool_.setMaxThreadCount(2);
    resume_bands_.setSingleShot(true);
    connect(&resume_bands_, &QTimer::timeout, this, [this]()
    {
        QMutexLocker locker(&mutex_);
        if (!task_queue_.isEmpty() && !abort_) { schedule_load(); }
    });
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
    QString seed = QString("thumb-v7|%1|%2|%3|%4|%5|%6")
                       .arg(task.target_size.width())
                       .arg(task.target_size.height())
                       .arg(version.bytes)
                       .arg(version.seconds)
                       .arg(version.nanos)
                       .arg(path);
    if (!task.clip.isEmpty())
    {
        seed.prepend(QString("band-v%1|%2|%3|").arg(lossless_band(task) ? 2 : 1).arg(task.clip.y()).arg(task.clip.height()));
    }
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
        if (job.interrupted && (!job.task.clip.isEmpty() || paths.size() >= kMaxParallelDecodes || job.cost >= kExclusiveDecodeBytes))
        {
            if (!job.task.clip.isEmpty() && !job.interrupted->exchange(true))
            {
                const auto gap = last_band_cancel_.isValid() ? last_band_cancel_.elapsed() : 0;
                if (gap > 0) { resume_delay_ms_ = gap < 100 ? std::clamp<int>(gap + 8, 16, 64) : 0; }
                last_band_cancel_.start();
            }
            else { *job.interrupted = true; }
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
        recent_.clear();
        // 在途解码仍会交付给请求者，但不再写入清空后的缓存。
        ++cache_generation_;
    }

    pipeline_->clear();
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
    // 待写任务通常与内存缓存共享图像，按两者较大的占用预留空间。
    const auto pixels = std::max<qint64>(cache_.totalCost(), disk_cache_.pending_bytes());
    const auto retained = pipeline_->retained_bytes() + pixels;
    return oversized <= 1 && regular + retained <= kDecodeBudgetBytes &&
           regular + oversized * kExclusiveDecodeBytes + retained <= decode_budget_;
}

bool image_loader::shares_rows(const decode_job& job) const
{
    const auto& task = job.task;
    if (task.clip.isEmpty() || !use_band_reader(task.original_size)) { return false; }
    const auto divisor = jpeg_divisor(task.original_size.width(), task.target_size.width());
    for (const auto& active : decoding_)
    {
        const auto& other = active.task;
        if (!active.cancelled && active.cache_generation == job.cache_generation &&
            other.path == task.path && other.original_size == task.original_size && active.version == job.version &&
            other.clip.intersects(task.clip) && jpeg_divisor(other.original_size.width(), other.target_size.width()) == divisor)
        {
            return true;
        }
    }
    return false;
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
        if (!job.ready || job.cache_generation != cache_generation_)
        {
            // 短暂乱序不改变优先级。慢查询允许后续已就绪的任务先走，同样受越过次数限制。
            if (i == 0 && job.waiting.elapsed() >= 8) { continue; }
            return;
        }
        const auto& task = job.task;
        const bool decode = !job.cache_key.isEmpty() && !cache_.contains(job.cache_key) && job.source == thumbnail_source::failed;
        if (decode && !job.task.clip.isEmpty() && decoding_.size() >= 2 && last_band_cancel_.isValid())
        {
            // 连续跳屏保留两路读取。停下后主动恢复正常并发。
            const auto remaining = resume_delay_ms_ - last_band_cancel_.elapsed();
            if (remaining > 0)
            {
                if (!resume_bands_.isActive()) { resume_bands_.start(int(remaining)); }
                continue;
            }
            last_band_cancel_.invalidate();
        }
        if (decode && (decoding_.contains(job.cache_key) || !has_decode_budget(job.cost) || shares_rows(job)))
        {
            if (decoding_.size() >= decode_pool_.maxThreadCount()) { return; }
            continue;
        }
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
        if (job.pass != thumbnail_pass::retry) { emit thumbnail_started(task.id, task.session_id); }
        if (decode) { start_decode(job); }
        else { emit thumbnail_loaded(task.id, task.path, image, task.session_id, job.source, image.isNull() ? image_version{} : job.version, task.clip); }
        return;
    }
}

void image_loader::start_probe(decode_job& pending)
{
    pending.queue_ns += pending.waiting.nsecsElapsed();
    pending.waiting.start();
    pending.probe = ++next_probe_;
    pending.cache_generation = cache_generation_;
    pending.ready = false;
    // 完整缩略图命中时直接复用缓存键，交付前仍由 load_next 校验文件版本。
    if (pending.task.clip.isEmpty() && pending.cache_key.isEmpty())
    {
        const auto* recent = recent_.object(pending.task.path);
        if (recent && recent->clip.isEmpty() && recent->target == pending.task.target_size &&
            recent->original == pending.task.original_size && cache_.contains(recent->key))
        {
            pending.version = recent->version;
            pending.cache_key = recent->key;
            pending.source = thumbnail_source::memory;
            pending.ready = true;
            return;
        }
    }
    ++probing_;
    probe_pool_.start([this, job = pending]() mutable
    {
        job.queue_ns += job.waiting.nsecsElapsed();
        job.version = image_version::read(job.task.path);
        std::optional<image_header> header;
        const auto probe_header = [&]() -> const image_header&
        {
            if (!header)
            {
                QElapsedTimer timer;
                timer.start();
                header = pipeline_->header(job.task.path, job.version);
                emit stage_sample(QStringLiteral("header_probe"), timer.nsecsElapsed());
            }
            return *header;
        };
        if (!job.task.clip.isEmpty() && !supports_band(job.task, probe_header())) { job.task.clip = {}; }
        job.cache_key = disk_cache_path(job.task, job.version);
        job.source = thumbnail_source::failed;
        QImage disk_image;
        if (!job.cache_key.isEmpty() && !abort_)
        {
            QString whole_key;
            if (!job.task.clip.isEmpty())
            {
                auto whole = job.task;
                whole.clip = {};
                whole_key = disk_cache_path(whole, job.version);
            }
            QMutexLocker locker(&mutex_);
            if (!whole_key.isEmpty() && cache_.contains(whole_key))
            {
                job.task.clip = {};
                job.cache_key = whole_key;
            }
            if (!job.task.original_size.isEmpty() && !cache_.contains(job.cache_key))
            {
                const auto* old = recent_.object(job.task.path);
                if (old && old->version == job.version && old->original == job.task.original_size &&
                    old->target.width() >= job.task.target_size.width() && old->target.height() >= job.task.target_size.height() &&
                    old->target.width() <= 1.5 * job.task.target_size.width() &&
                    (old->clip.isEmpty() || (!job.task.clip.isEmpty() && old->clip.contains(job.task.clip))) &&
                    cache_.contains(old->key))
                {
                    job.cache_key = old->key;
                    job.task.clip = old->clip;
                }
            }
            const bool cached = cache_.contains(job.cache_key);
            locker.unlock();
            if (cached) { job.source = thumbnail_source::memory; }
            else
            {
                QElapsedTimer timer;
                timer.start();
                disk_image = read_thumbnail(job.cache_key, job.task.target_size);
                if (disk_image.isNull() && !whole_key.isEmpty())
                {
                    disk_image = read_thumbnail(whole_key, job.task.target_size);
                    if (!disk_image.isNull())
                    {
                        job.task.clip = {};
                        job.cache_key = whole_key;
                    }
                }
#ifdef IMAGEVIEWER_JPEG_BANDS
                if (disk_image.isNull() && lossless_band(job.task))
                {
                    disk_image = pipeline_->rows.compose(job.task, job.version, read_thumbnail);
                    job.composed = !disk_image.isNull();
                }
#endif
                emit stage_sample(QStringLiteral("disk_lookup"), timer.nsecsElapsed());
                if (disk_image.isNull())
                {
                    const auto& info = probe_header();
                    job.cost = estimate_decode_bytes(job.task, info);
                    if (job.pass != thumbnail_pass::retry)
                    {
                        job.pass = thumbnail_pass::normal;
                        const auto bytes = estimate_stream_bytes(job.task, info);
                        if (bytes > 0 && bytes < job.cost)
                        {
                            job.pass = thumbnail_pass::stream;
                            job.fallback_cost = std::exchange(job.cost, bytes);
                        }
                    }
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
            remember(job, disk_image);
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
    decode_pool_.start([this, task = job.task, key = job.cache_key, version = job.version,
                        pass = job.pass, interrupted = job.interrupted]()
    {
        QElapsedTimer timer;
        timer.start();
        const auto cpu_start = thread_cpu_ns();
        QImage image;
        bool jpeg = false;
        image_file file(task.path, [&interrupted]() { return interrupted->load(); });
        if (!*interrupted && file.open(QIODevice::ReadOnly))
        {
            QImageReader reader(&file);
            const auto format = reader.format();
            jpeg = format == "jpeg" || format == "jpg";
            // 16 位结果在交付前转换，减少等待期间占用的内存。
            thumbnail_timing timing;
            const auto preview = [&](const QImage& draft)
            {
                if (!*interrupted && version == image_version::read(task.path)) { emit thumbnail_preview(task, draft); }
            };
            image = to_display_format(decode_thumbnail(*pipeline_, reader, file, task, version, pass, *interrupted, timing, preview));
            emit stage_sample(QStringLiteral("pixel_read"), timing.read_ns);
            emit stage_sample(QStringLiteral("scale_convert"), timing.after_read.isValid() ? timing.after_read.nsecsElapsed() : 0);
        }
        if (*interrupted)
        {
            emit stage_sample(QStringLiteral("interrupted_work"), timer.nsecsElapsed());
            const auto cpu_end = thread_cpu_ns();
            if (cpu_start >= 0 && cpu_end >= cpu_start) { emit stage_sample(QStringLiteral("interrupted_cpu"), cpu_end - cpu_start); }
        }
        QMetaObject::invokeMethod(this, [this, key, image, jpeg]() { finish_decode(key, image, jpeg); }, Qt::QueuedConnection);
    });
}

void image_loader::remember(const decode_job& job, const QImage& image)
{
    // 原生行、解码会话和成品共享常驻额度，保留至少 3 MiB 用于短距离回滚。
    constexpr qint64 mib = 1024 * 1024;
    const auto retained = pipeline_->retained_bytes();
    qint64 available = std::min(kDecodeBudgetBytes, decode_budget_) - retained;
    for (const auto& active : std::as_const(decoding_)) { available -= active.cost; }
    const auto window = std::max(3 * mib, std::min(8 * mib - retained, available));
    const auto limit = std::clamp<qsizetype>(image.sizeInBytes(), window, kThumbnailCacheMiB * mib);
    cache_.setMaxCost(limit);
    const auto& task = job.task;
    if (cache_.insert(job.cache_key, new QImage(image), image.sizeInBytes()) && !task.original_size.isEmpty())
    {
        recent_.insert(task.path, new recent_thumbnail{job.version, job.cache_key, task.original_size, task.target_size, task.clip});
#ifdef IMAGEVIEWER_JPEG_BANDS
        if (!job.composed && lossless_band(task))
        {
            pipeline_->rows.remember_thumbnail(task, job.version, job.cache_key);
        }
#endif
    }
}

void image_loader::finish_decode(const QString& cache_key, const QImage& image, bool jpeg)
{
    QMutexLocker locker(&mutex_);
    auto job = decoding_.take(cache_key);
    schedule_load();
    // 流式读取不适用时先归还预算，再排队申请常规解码空间。
    if (image.isNull() && job.pass == thumbnail_pass::stream && !abort_ && !job.cancelled)
    {
        job.pass = thumbnail_pass::retry;
        job.cost = job.fallback_cost;
        job.queue_ns = 0;
        job.waiting.start();
        task_queue_.prepend(std::move(job));
        return;
    }
    locker.unlock();

    if (job.interrupted && *job.interrupted) { return; }
    const bool valid = !image.isNull() && image_version::read(job.task.path) == job.version;
    if (valid && job.cache_generation == cache_generation_)
    {
        locker.relock();
        remember(job, image);
        locker.unlock();
    }
    // 停止后未执行的解码没有结果，不能当作失败交付。
    if (job.cancelled || abort_) { return; }
    if (!valid)
    {
        emit thumbnail_loaded(job.task.id, job.task.path, QImage(), job.task.session_id, thumbnail_source::failed);
        return;
    }
    emit thumbnail_loaded(job.task.id, job.task.path, image, job.task.session_id, thumbnail_source::decoded, job.version, job.task.clip);
    // 交付期间也可能清空缓存，写盘前重新确认。
    if (job.cache_generation == cache_generation_)
    {
        QElapsedTimer timer;
        timer.start();
        // 可拼接分段必须无损，避免新区域混入二次 JPEG 压缩产生的误差。
        const bool opaque_jpeg = jpeg && !image.hasAlphaChannel() && !lossless_band(job.task);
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
