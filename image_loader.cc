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
#include "image_loader.h"
#include "capture_info.h"
#ifdef __GLIBC__
#include <malloc.h>
#endif

namespace
{
constexpr int kThumbnailCacheVersion = 6;
constexpr qint64 kMaxDiskCacheBytes = 128LL * 1024 * 1024;
constexpr int kMaxDiskCacheFiles = 1000;
constexpr int kCacheRetainPercent = 80;
constexpr int kPngCompression = 15;
constexpr int kJpegQuality = 95;
}

image_loader::image_loader(QObject* parent) : QObject(parent), abort_(false)
{
    cache_.setMaxCost(kThumbnailCacheMiB * 1024 * 1024);
    disk_cache_dir_ = QStandardPaths::writableLocation(QStandardPaths::CacheLocation) + "/thumbnails";
    QDir().mkpath(disk_cache_dir_);
    cleanup_disk_cache();
}

image_loader::~image_loader() { stop(); }

void image_loader::stop()
{
    abort_ = true;
}

QString image_loader::disk_cache_path(const load_task& task) const
{
    QFileInfo file_info(task.path);
    const QString cache_seed =
        QString("%1|%2|%3|%4|%5x%6")
            .arg(kThumbnailCacheVersion)
            .arg(file_info.absoluteFilePath())
            .arg(file_info.lastModified().toMSecsSinceEpoch())
            .arg(file_info.size())
            .arg(task.target_size.width())
            .arg(task.target_size.height());
    const QByteArray hash = QCryptographicHash::hash(cache_seed.toUtf8(), QCryptographicHash::Sha1).toHex();
    return disk_cache_dir_ + "/" + QString::fromLatin1(hash) + ".thumb";
}

void image_loader::cleanup_disk_cache()
{
    QDir cache_dir(disk_cache_dir_);
    QFileInfoList files =
        cache_dir.entryInfoList(QDir::Files, QDir::Time | QDir::Reversed);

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
    {
        QMutexLocker locker(&mutex_);
        cache_.clear();
    }

    QDir cache_dir(disk_cache_dir_);
    const QFileInfoList files = cache_dir.entryInfoList(QDir::Files);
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
            is_loading_ = false;
            return;
        }
        current_task = task_queue_.takeFirst();
    }

    emit thumbnail_started(current_task.id, current_task.session_id);
    load_image_internal(current_task);
    QMetaObject::invokeMethod(this, &image_loader::load_next, Qt::QueuedConnection);
}

void image_loader::load_image_internal(const load_task& current_task)
{
    const QString cache_key = disk_cache_path(current_task);

    {
        QMutexLocker locker(&mutex_);
        if (cache_.contains(cache_key))
        {
            emit thumbnail_loaded(current_task.id, current_task.path, *cache_.object(cache_key), current_task.session_id, thumbnail_source::memory);
            return;
        }
    }

    QImage image(cache_key);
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
        emit thumbnail_loaded(current_task.id, current_task.path, image, current_task.session_id, thumbnail_source::disk);
        return;
    }

    QImageReader reader(current_task.path);
    reader.setAutoTransform(true);

    const QSize source_size = reader.size();
    const auto orientation = read_orientation(reader, current_task.path);
    const bool supports_scaled_size = reader.supportsOption(QImageIOHandler::ScaledSize);

    if (source_size.isValid())
    {
        const double estimated_mb =
            (static_cast<double>(source_size.width()) * source_size.height() * 4.0) / (1024.0 * 1024.0);
        const bool exceeds_allocation_limit = estimated_mb > kMaxImageAllocMB;

        if (supports_scaled_size && !current_task.target_size.isEmpty())
        {
            QSize scaled_size = current_task.target_size;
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
            emit thumbnail_loaded(current_task.id, current_task.path, QImage(), current_task.session_id, thumbnail_source::failed);
            return;
        }
    }

    // 解码完成后，自动探测到的格式可能已被清空。
    const QByteArray source_format = reader.format();
    image = reader.read().transformed(orientation.correction);
    if (!image.isNull())
    {
        if (!current_task.target_size.isEmpty() &&
            (image.width() > current_task.target_size.width() || image.height() > current_task.target_size.height()))
        {
            image = image.scaled(current_task.target_size, Qt::KeepAspectRatio, Qt::SmoothTransformation);
        }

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

        emit thumbnail_loaded(current_task.id, current_task.path, image, current_task.session_id, thumbnail_source::decoded);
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
    emit thumbnail_loaded(current_task.id, current_task.path, image, current_task.session_id, thumbnail_source::failed);
}
