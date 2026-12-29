#include "file_scanner.h"
#include "capture_info.h"
#include <algorithm>
#include <array>
#include <utility>
#include <QCollator>
#include <QDirIterator>
#include <QImageReader>
#include <QElapsedTimer>
#include <QFileInfo>
#include <QFile>
#include <QDateTime>
#include <QDebug>
#include <QLocale>
#include <QThread>
#include <QThreadPool>
#include <QtConcurrentMap>
#ifdef Q_OS_LINUX
#include <fcntl.h>
#endif

namespace
{
constexpr qsizetype kEmitBatchSize = 500;
constexpr int kSortByModifiedTime = 1;
constexpr int kSortByFileSize = 2;

struct scanned_image
{
    QString path;
    qsizetype name_offset;
    qint64 sort_value;
};

auto image_order(const QLocale& locale, bool descending)
{
    QCollator collator(locale);
    collator.setNumericMode(true);
    collator.setCaseSensitivity(Qt::CaseInsensitive);

    return [collator, descending](const scanned_image& a, const scanned_image& b)
    {
        if (a.sort_value != b.sort_value)
        {
            return descending ? a.sort_value > b.sort_value : a.sort_value < b.sort_value;
        }
        int cmp = collator.compare(QStringView(a.path).sliced(a.name_offset), QStringView(b.path).sliced(b.name_offset));
        if (!cmp) { cmp = QString::compare(a.path, b.path, Qt::CaseInsensitive); }
        // 在区分大小写的文件系统上，两个不同目录可能仅大小写不同。
        if (!cmp) { cmp = QString::compare(a.path, b.path, Qt::CaseSensitive); }
        return descending ? cmp > 0 : cmp < 0;
    };
}

QSize read_image_size(const QString& path)
{
    QFile file(path);
    QIODevice::OpenMode flags = QIODevice::ReadOnly;
#ifndef Q_OS_WIN
    flags |= QIODevice::Unbuffered;
#endif
    if (!file.open(flags))
    {
        return {};
    }
#ifdef Q_OS_LINUX
    // 这里只读元数据，避免为每个文件预读后续像素数据。
    posix_fadvise(file.handle(), 0, 0, POSIX_FADV_RANDOM);
#endif
    QImageReader reader(&file);
    QSize size = reader.size();
    if (!size.isValid())
    {
        return {};
    }
    if (read_orientation(reader, path).swaps_axes)
    {
        size.transpose();
    }
    return size;
}
}

file_scanner::file_scanner(QObject* parent) : QObject(parent) {}

file_scanner::~file_scanner() { stop_scan(); }

void file_scanner::start_scan(const QString& dir_path, int session_id, int sort_mode, bool descending)
{
    if (session_id != scan_generation_)
    {
        return;
    }
    const QFileInfo root(dir_path);
    if (!root.isDir() || !root.isReadable())
    {
        emit scan_failed("无法读取此文件夹，请检查路径和访问权限", session_id);
        return;
    }
    QElapsedTimer timer;
    timer.start();

    QStringList filters;
    filters << "*.jpg" << "*.jpeg" << "*.png" << "*.bmp" << "*.gif" << "*.webp";

    QDirIterator it(dir_path, filters, QDir::Files, QDirIterator::Subdirectories);
    QList<scanned_image> scanned_images;

    while (it.hasNext())
    {
        if (session_id != scan_generation_)
        {
            break;
        }

        QString file_path = it.next();
        qint64 value = 0;
        if (sort_mode == kSortByModifiedTime) { value = it.fileInfo().lastModified().toMSecsSinceEpoch(); }
        if (sort_mode == kSortByFileSize) { value = it.fileInfo().size(); }
        scanned_images.append({file_path, file_path.lastIndexOf('/') + 1, value});
    }

    if (session_id != scan_generation_)
    {
        return;
    }

    QLocale locale = QLocale().collation();
    if (locale.language() == QLocale::C) { locale = QLocale(QLocale::English); }
    const auto less = image_order(locale, descending);
    const auto first_end = scanned_images.begin() + std::min(kEmitBatchSize, scanned_images.size());
    if (first_end != scanned_images.end())
    {
        std::nth_element(scanned_images.begin(), first_end, scanned_images.end(), less);
    }
    std::sort(scanned_images.begin(), first_end, less);

    if (session_id != scan_generation_)
    {
        return;
    }
    emit scan_prepared(scanned_images.size(), session_id);

    QThreadPool pool;
    pool.setMaxThreadCount(std::clamp(QThread::idealThreadCount(), 1, 4));
    const auto read_size = [this, session_id](image_meta& image)
    {
        if (session_id != scan_generation_) { return; }
        image.original_size = read_image_size(image.path);
    };

    int total_count = 0;
    QList<image_meta> batch;
    batch.reserve(static_cast<int>(kEmitBatchSize));

    for (qsizetype i = 0; i < scanned_images.size(); i += kEmitBatchSize)
    {
        if (session_id != scan_generation_)
        {
            return;
        }

        if (i == kEmitBatchSize)
        {
            const auto last = scanned_images.end();
            if (pool.maxThreadCount() == 1 || last - first_end < 2 * kEmitBatchSize)
            {
                std::sort(first_end, last, less);
            }
            else
            {
                const auto middle = first_end + (last - first_end) / 2;
                std::nth_element(first_end, middle, last, less);
                std::array halves = {std::pair(first_end, middle), std::pair(middle, last)};
                QtConcurrent::blockingMap(&pool, halves.begin(), halves.end(), [locale, descending](auto range)
                {
                    std::sort(range.first, range.second, image_order(locale, descending));
                });
            }
        }
        qsizetype end = std::min(i + kEmitBatchSize, scanned_images.size());
        for (qsizetype j = i; j < end; ++j)
        {
            batch.append({scanned_images[j].path, {}});
        }
        if (batch.size() == kEmitBatchSize && pool.maxThreadCount() > 1)
        {
            QtConcurrent::blockingMap(&pool, batch, read_size);
        }
        else
        {
            for (auto& image : batch) { read_size(image); }
        }
        batch.removeIf([](const image_meta& image) { return !image.original_size.isValid(); });

        if (!batch.isEmpty() && session_id == scan_generation_)
        {
            total_count += static_cast<int>(batch.size());
            emit images_scanned_batch(batch, session_id);
            batch.clear();
        }
    }

    if (session_id == scan_generation_)
    {
        emit scan_finished(total_count, timer.elapsed(), session_id);
    }
}

int file_scanner::stop_scan() { return ++scan_generation_; }
