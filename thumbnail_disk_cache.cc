#include "thumbnail_disk_cache.h"

#include <algorithm>
#include <QBuffer>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QImageWriter>
#include <QRegularExpression>
#include <QSaveFile>
#include <QTemporaryFile>

namespace
{
constexpr qint64 kMaxDiskCacheBytes = 128LL * 1024 * 1024;
constexpr int kMaxDiskCacheFiles = 1000;
constexpr int kCacheRetainPercent = 80;
constexpr int kPngCompression = 15;
constexpr int kJpegQuality = 95;
constexpr int kEncodeThreads = 2;
constexpr int kMaxPendingKiB = 16 * 1024;

QFileInfoList thumbnail_files(const QString& directory)
{
    static const QRegularExpression name("^[0-9a-fA-F]{64}[.]thumb$");
    auto files = QDir(directory).entryInfoList({"*.thumb"}, QDir::Files | QDir::NoSymLinks, QDir::Unsorted);
    files.removeIf([](const QFileInfo& file) { return !name.match(file.fileName()).hasMatch(); });
    return files;
}

// 先在内存中编码：Qt 的 PNG 编码器在写入中途失败时会泄漏内存。
QByteArray encode_thumbnail(const QImage& image, bool jpeg)
{
    QByteArray encoded;
    QBuffer buffer(&encoded);
    QImageWriter writer(&buffer, jpeg ? "JPEG" : "PNG");
    if (jpeg) { writer.setQuality(kJpegQuality); }
    else { writer.setCompression(kPngCompression); }
    return writer.write(image) ? encoded : QByteArray();
}

// 向上取整到 KiB；先限制到预算上限，避免溢出，也让超大单图能够取得全部预算。
int pending_cost(qint64 bytes)
{
    return static_cast<int>((std::clamp<qint64>(bytes, 1, kMaxPendingKiB * 1024LL) + 1023) / 1024);
}

bool write_thumbnail(const QFileInfo& target, const QByteArray& encoded)
{
    if (target.isSymLink()) { return false; }
    if (target.exists())
    {
        if (!target.isFile()) { return false; }
        QSaveFile file(target.filePath());
        return file.open(QIODevice::WriteOnly) && file.write(encoded) == encoded.size() && file.commit();
    }

    QTemporaryFile file(target.filePath() + ".XXXXXX");
    if (!file.open() || file.write(encoded) != encoded.size() || !file.flush() || !file.rename(target.filePath()))
    {
        return false;
    }
    file.setAutoRemove(false);
    return true;
}
}

thumbnail_disk_cache::thumbnail_disk_cache(const QString& directory) : directory_(directory), budget_(kMaxPendingKiB)
{
    pool_.setMaxThreadCount(kEncodeThreads);
    QDir().mkpath(directory_);
}

thumbnail_disk_cache::~thumbnail_disk_cache() { pool_.waitForDone(); }

bool thumbnail_disk_cache::try_store(const QString& path, const QImage& image, bool jpeg)
{
    const int cost = pending_cost(image.sizeInBytes());
    if (!budget_.tryAcquire(cost)) { return false; }
    pool_.start([this, path, image, jpeg, cost]()
    {
        if (!discard_)
        {
            const auto encoded = encode_thumbnail(image, jpeg);
            if (!encoded.isEmpty()) { write(path, encoded); }
        }
        budget_.release(cost);
    });
    return true;
}

qint64 thumbnail_disk_cache::pending_bytes() const
{
    return qint64{kMaxPendingKiB - budget_.available()} * 1024;
}

void thumbnail_disk_cache::trim_later()
{
    pool_.start([this]()
    {
        const QMutexLocker locker(&mutex_);
        if (!counted_) { trim(); }
    });
}

void thumbnail_disk_cache::clear()
{
    discard_ = true;
    pool_.waitForDone();
    discard_ = false;

    const QMutexLocker locker(&mutex_);
    for (const auto& file : thumbnail_files(directory_)) { QFile::remove(file.absoluteFilePath()); }
    // 下次写入前重新计数，删除失败的文件也会计入。
    counted_ = false;
}

void thumbnail_disk_cache::write(const QString& path, const QByteArray& encoded)
{
    const QMutexLocker locker(&mutex_);
    if (!counted_) { trim(); }
    const QFileInfo previous(path);
    const bool existed = previous.exists();
    const qint64 previous_size = existed ? previous.size() : 0;
    if (!write_thumbnail(previous, encoded)) { return; }
    bytes_ += encoded.size() - previous_size;
    files_ += existed ? 0 : 1;
    if (bytes_ > kMaxDiskCacheBytes || files_ > kMaxDiskCacheFiles) { trim(); }
}

void thumbnail_disk_cache::trim()
{
    QFileInfoList files = thumbnail_files(directory_);

    qint64 total_size = 0;
    for (const QFileInfo& file_info : files)
    {
        total_size += file_info.size();
    }

    if (total_size > kMaxDiskCacheBytes || files.size() > kMaxDiskCacheFiles)
    {
        std::sort(files.begin(), files.end(), [](const QFileInfo& a, const QFileInfo& b)
        {
            return a.lastModified() < b.lastModified();
        });
        while (!files.isEmpty() && (total_size > kMaxDiskCacheBytes * kCacheRetainPercent / 100 ||
                                    files.size() > kMaxDiskCacheFiles * kCacheRetainPercent / 100))
        {
            const QFileInfo file_info = files.takeFirst();
            total_size -= file_info.size();
            QFile::remove(file_info.absoluteFilePath());
        }
    }
    bytes_ = total_size;
    files_ = files.size();
    counted_ = true;
}
