#include <cmath>
#include <algorithm>
#include <QCryptographicHash>
#include <QDebug>
#include <QBuffer>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QMetaObject>
#include <QImageReader>
#include <QImageWriter>
#include <QSaveFile>
#include <QStandardPaths>
#include <QRegularExpression>
#include <QtConcurrentRun>
#include <QThread>
#include "image_loader.h"
#include "capture_info.h"
#include "image_decode.h"
#ifdef __GLIBC__
#include <malloc.h>
#endif
#ifdef Q_OS_LINUX
#include <memory>
#include <sys/mman.h>
#include <unistd.h>
#endif

namespace
{
constexpr qint64 kMaxDiskCacheBytes = 128LL * 1024 * 1024;
constexpr int kMaxDiskCacheFiles = 1000;
constexpr int kCacheRetainPercent = 80;
constexpr int kPngCompression = 15;
constexpr int kJpegQuality = 95;
constexpr int kMaxParallelDecodes = 4;
constexpr qint64 kMaxPrefetchBytes = 16 * 1024 * 1024;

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

QFileInfoList thumbnail_files(const QString& directory)
{
    static const QRegularExpression name("^[0-9a-fA-F]{64}[.]thumb$");
    auto files = QDir(directory).entryInfoList({"*.thumb"}, QDir::Files | QDir::NoSymLinks, QDir::Time | QDir::Reversed);
    files.removeIf([](const QFileInfo& file) { return !name.match(file.fileName()).hasMatch(); });
    return files;
}

QByteArray thumbnail_format(QFile& file)
{
    const auto header = file.peek(8);
    if (header == QByteArrayLiteral("\x89PNG\r\n\x1a\n")) { return "png"; }
    if (header.startsWith("\xff\xd8")) { return "jpeg"; }
    return {};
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
    return reader.read();
}

bool can_prefetch(QSize size)
{
    constexpr qint64 bytes_per_pixel_with_copy = 2 * sizeof(QRgba64);
    constexpr auto max_pixels = kMaxImageAllocMB * 1024LL * 1024 / kMaxParallelDecodes / bytes_per_pixel_with_copy;
    return !size.isEmpty() && qint64{size.width()} * size.height() <= max_pixels;
}

#ifdef Q_OS_LINUX
void discard_png_pixels(QImage& image)
{
    constexpr qsizetype min_bytes = 4 * 1024 * 1024;
    if (image.sizeInBytes() < min_bytes || !image.isDetached()) { return; }

    // 工作线程的堆可能保留整张原图。只归还像素范围内的完整页，避免影响相邻分配。
    static const long page_size = sysconf(_SC_PAGESIZE);
    if (page_size <= 0) { return; }
    void* pixels = image.bits();
    size_t bytes = image.sizeInBytes();
    if (pixels && std::align(page_size, page_size, pixels, bytes))
    {
        madvise(pixels, bytes - bytes % page_size, MADV_DONTNEED);
    }
}
#endif

QImage decode_thumbnail(QImageReader& reader, const load_task& task)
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

    QImage image = reader.read().transformed(orientation.correction);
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
        if (reader.format() == "png") { discard_png_pixels(image); }
#endif
        return thumbnail;
    }
    return image;
}
}

image_loader::image_loader(QObject* parent) : QObject(parent), prefetch_pool_(this), abort_(false)
{
    prefetch_pool_.setMaxThreadCount(std::clamp(QThread::idealThreadCount(), 1, kMaxParallelDecodes) - 1);
    cache_.setMaxCost(kThumbnailCacheMiB * 1024 * 1024);
    disk_cache_dir_ = thumbnail_directory();
    QDir().mkpath(disk_cache_dir_);
    cleanup_disk_cache();
}

image_loader::~image_loader() { stop(); }

void image_loader::stop()
{
    abort_ = true;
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

void image_loader::cleanup_disk_cache()
{
    QFileInfoList files = thumbnail_files(disk_cache_dir_);

    qint64 total_size = 0;
    for (const QFileInfo& file_info : files)
    {
        total_size += file_info.size();
    }

    const bool exceeds_budget = total_size > kMaxDiskCacheBytes || files.size() > kMaxDiskCacheFiles;
    while (exceeds_budget && !files.isEmpty() &&
           (total_size > kMaxDiskCacheBytes * kCacheRetainPercent / 100 ||
            files.size() > kMaxDiskCacheFiles * kCacheRetainPercent / 100))
    {
        QFileInfo file_info = files.takeFirst();
        total_size -= file_info.size();
        QFile::remove(file_info.absoluteFilePath());
    }
    disk_cache_bytes_ = total_size;
    disk_cache_files_ = files.size();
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
        task_queue_.append(task);
    }

    if (!task_queue_.isEmpty() && !is_loading_ && !abort_)
    {
        is_loading_ = true;
        QMetaObject::invokeMethod(this, &image_loader::load_next, Qt::QueuedConnection);
    }
}

void image_loader::cancel_thumbnails(const QList<QString>& paths)
{
    QMutexLocker locker(&mutex_);
    task_queue_.removeIf([&paths](const load_task& task) { return paths.contains(task.path); });
}

void image_loader::prioritize_thumbnails(const QList<quint64>& ids)
{
    QMutexLocker locker(&mutex_);
    const auto rank = [&ids](quint64 id)
    {
        const qsizetype index = ids.indexOf(id);
        return index < 0 ? ids.size() : index;
    };
    std::sort(task_queue_.begin(), task_queue_.end(), [&](const load_task& left, const load_task& right)
    {
        return rank(left.id) < rank(right.id);
    });
}

void image_loader::clear_all()
{
    QMutexLocker locker(&mutex_);
    task_queue_.clear();
}

void image_loader::clear_cache()
{
    discard_prefetch();
    {
        QMutexLocker locker(&mutex_);
        cache_.clear();
    }

    const QFileInfoList files = thumbnail_files(disk_cache_dir_);
    for (const QFileInfo& file_info : files)
    {
        QFile::remove(file_info.absoluteFilePath());
    }
    disk_cache_bytes_ = 0;
    disk_cache_files_ = 0;
#ifdef __GLIBC__
    malloc_trim(0);
#endif
}

void image_loader::load_next()
{
    load_task current_task;
    {
        QMutexLocker locker(&mutex_);
        if (abort_ || task_queue_.isEmpty())
        {
            discard_prefetch();
            is_loading_ = false;
            return;
        }
        current_task = task_queue_.takeFirst();
    }

    emit thumbnail_started(current_task.id, current_task.session_id);
    load_image_internal(current_task);
    QMetaObject::invokeMethod(this, &image_loader::load_next, Qt::QueuedConnection);
}

void image_loader::discard_prefetch()
{
    prefetched_.clear();
    prefetch_pool_.clear();
}

void image_loader::prefetch_thumbnails(const QString& current_key)
{
    QMutexLocker locker(&mutex_);
    const auto candidates = task_queue_.mid(0, prefetch_pool_.maxThreadCount());
    locker.unlock();
    QHash<QString, QFuture<QImage>> next;
    for (const auto& task : candidates)
    {
        const auto version = image_version::read(task.path);
        if (version.bytes <= 0 || version.bytes > kMaxPrefetchBytes) { continue; }
        const auto key = disk_cache_path(task, version);
        if (key == current_key || next.contains(key)) { continue; }
        if (prefetched_.contains(key))
        {
            next.insert(key, prefetched_.take(key));
            continue;
        }
        if (QFileInfo::exists(key)) { continue; }
        QMutexLocker lock(&mutex_);
        if (cache_.contains(key)) { continue; }
        lock.unlock();
        next.insert(key, QtConcurrent::run(&prefetch_pool_, [task]()
        {
            QFile file(task.path);
            if (!file.open(QIODevice::ReadOnly) || file.size() > kMaxPrefetchBytes) { return QImage(); }
            const auto format = thumbnail_format(file);
            if (format.isEmpty()) { return QImage(); }
            QImageReader reader(&file, format);
            reader.setAutoDetectImageFormat(false);
            if (!can_prefetch(reader.size())) { return QImage(); }
            return decode_thumbnail(reader, task);
        }));
    }
    for (auto& obsolete : prefetched_) { obsolete.cancel(); }
    prefetched_ = std::move(next);
}

void image_loader::load_image_internal(const load_task& current_task)
{
    const auto version = image_version::read(current_task.path);
    const QString cache_key = disk_cache_path(current_task, version);
    if (cache_key.isEmpty())
    {
        emit thumbnail_loaded(current_task.id, current_task.path, QImage(), current_task.session_id, thumbnail_source::failed);
        return;
    }

    {
        QMutexLocker locker(&mutex_);
        if (cache_.contains(cache_key))
        {
            emit thumbnail_loaded(current_task.id, current_task.path, *cache_.object(cache_key), current_task.session_id, thumbnail_source::memory, version);
            return;
        }
    }

    QImage image = read_thumbnail(cache_key, current_task.target_size);
    if (!image.isNull())
    {
        const auto format = image.hasAlphaChannel() ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB32;
        if (image.format() != format)
        {
            image = image.convertToFormat(format);
        }

        QMutexLocker locker(&mutex_);
        cache_.insert(cache_key, new QImage(image), image.sizeInBytes());
        locker.unlock();
        emit thumbnail_loaded(current_task.id, current_task.path, image, current_task.session_id, thumbnail_source::disk, version);
        return;
    }

    QImageReader reader(current_task.path);
    const auto source_format = reader.format();
    if ((source_format == "png" || source_format == "jpeg") && can_prefetch(reader.size()))
    {
        auto pending = prefetched_.take(cache_key);
        prefetch_thumbnails(cache_key);
        if (!pending.isCanceled()) { image = pending.result(); }
    }
    else if (!prefetched_.isEmpty() || prefetch_pool_.activeThreadCount())
    {
        discard_prefetch();
        prefetch_pool_.waitForDone();
    }
    if (image.isNull())
    {
        image = decode_thumbnail(reader, current_task);
    }
    if (!image.isNull() && image_version::read(current_task.path) == version)
    {
        const auto format = image.hasAlphaChannel() ? QImage::Format_ARGB32_Premultiplied : QImage::Format_RGB32;
        if (image.format() != format)
        {
            image = image.convertToFormat(format);
        }
        {
            QMutexLocker locker(&mutex_);
            auto cost = image.sizeInBytes();
            cache_.insert(cache_key, new QImage(image), cost);
        }

        emit thumbnail_loaded(current_task.id, current_task.path, image, current_task.session_id, thumbnail_source::decoded, version);
        const QFileInfo previous(cache_key);
        const bool existed = previous.exists();
        const qint64 previous_size = previous.size();
        const bool jpeg = (source_format == "jpeg" || source_format == "jpg") && !image.hasAlphaChannel();
        // 先在内存中编码：Qt 的 PNG 编码器在写入中途失败时会泄漏内存。
        QByteArray encoded;
        QBuffer buffer(&encoded);
        QImageWriter writer(&buffer, jpeg ? "JPEG" : "PNG");
        if (jpeg)
        {
            writer.setQuality(kJpegQuality);
        }
        else
        {
            writer.setCompression(kPngCompression);
        }
        if (!writer.write(image))
        {
            return;
        }
        // 写完整后才替换正式文件，磁盘写满或进程中断不会留下残缺的缩略图。
        QSaveFile cache_file(cache_key);
        if (cache_file.open(QIODevice::WriteOnly) && cache_file.write(encoded) == encoded.size() && cache_file.commit())
        {
            disk_cache_bytes_ += QFileInfo(cache_key).size() - previous_size;
            disk_cache_files_ += existed ? 0 : 1;
            if (disk_cache_bytes_ > kMaxDiskCacheBytes || disk_cache_files_ > kMaxDiskCacheFiles)
            {
                cleanup_disk_cache();
            }
        }
        return;
    }
    emit thumbnail_loaded(current_task.id, current_task.path, QImage(), current_task.session_id, thumbnail_source::failed);
}
