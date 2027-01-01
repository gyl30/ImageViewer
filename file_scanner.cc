#include "file_scanner.h"
#include "image_pipeline.h"
#include "capture_info.h"
#include "image_size_store.h"
#include <algorithm>
#include <array>
#include <optional>
#include <utility>
#include <vector>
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
#include <QTimeZone>
#include <QtConcurrentMap>
#include <QtConcurrentRun>
#ifdef Q_OS_LINUX
#include <fcntl.h>
#endif
#ifdef Q_OS_UNIX
#include <sys/stat.h>
#endif

namespace
{
constexpr qsizetype kEmitBatchSize = 500;
constexpr int kSortByName = 0;
constexpr int kSortByModifiedTime = 1;
constexpr int kSortByFileSize = 2;

struct scanned_image
{
    QString path;
    qsizetype name_offset;
    qint64 sort_value;
    std::optional<QCollatorSortKey> name_key;
};

struct pending_image
{
    image_meta meta;
    quint64 key = 0;
    file_stamp stamp;
    bool reused = false;
};

bool is_image_name(QStringView name)
{
    static constexpr std::array suffixes = {QLatin1String(".jpg"), QLatin1String(".jpeg"), QLatin1String(".png"),
                                            QLatin1String(".bmp"), QLatin1String(".gif"), QLatin1String(".webp")};
    return std::any_of(suffixes.begin(), suffixes.end(), [name](QLatin1String suffix)
    {
        return name.endsWith(suffix, Qt::CaseInsensitive);
    });
}

qint64 modified_msecs(const QFileInfo& info)
{
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    // 只取时间戳，避免逐个文件换算本地时区。
    return info.lastModified(QTimeZone::UTC).toMSecsSinceEpoch();
#else
    return info.lastModified().toMSecsSinceEpoch();
#endif
}

QCollator name_collator(const QLocale& locale)
{
    QCollator collator(locale);
    collator.setNumericMode(true);
    collator.setCaseSensitivity(Qt::CaseInsensitive);
    return collator;
}

// 只在按名称排序、且规模适中时生成排序键，避免每次比较都重新解析数字和本地化字符。
void prepare_name_keys(QThreadPool& pool, QList<scanned_image>& images, const QLocale& locale,
                       const std::atomic<int>& generation, int session)
{
#ifdef Q_OS_WIN
    // Windows 上 Qt 的数字排序键与直接比较结果不同，大小图库统一用 compare。
    constexpr qsizetype kMaxKeys = 0;
#else
    constexpr qsizetype kMaxKeys = 128 * 1024;
#endif
    const auto count = images.size();
    if (count < 2 * kEmitBatchSize || count > kMaxKeys) { return; }
    auto* data = images.data();
    std::array parts = {0, 1, 2, 3};
    const auto part_count = static_cast<qsizetype>(parts.size());
    QtConcurrent::blockingMap(&pool, parts.begin(), parts.end(), [&](int part)
    {
        const auto collator = name_collator(locale);
        const auto end = count * (part + 1) / part_count;
        for (auto i = count * part / part_count; i < end && generation == session; ++i)
        {
            auto& item = data[i];
            const auto name = QStringView(item.path).sliced(item.name_offset);
            item.name_key = collator.sortKey(QString::fromRawData(name.data(), name.size()));
        }
    });
}

auto image_order(const QLocale& locale, bool descending)
{
    return [collator = name_collator(locale), descending](const scanned_image& a, const scanned_image& b)
    {
        if (a.sort_value != b.sort_value)
        {
            return descending ? a.sort_value > b.sort_value : a.sort_value < b.sort_value;
        }
        int cmp = a.name_key && b.name_key
                      ? a.name_key->compare(*b.name_key)
                      : collator.compare(QStringView(a.path).sliced(a.name_offset), QStringView(b.path).sliced(b.name_offset));
        if (!cmp) { cmp = QString::compare(a.path, b.path, Qt::CaseInsensitive); }
        // 在区分大小写的文件系统上，两个不同目录可能仅大小写不同。
        if (!cmp) { cmp = QString::compare(a.path, b.path, Qt::CaseSensitive); }
        return descending ? cmp > 0 : cmp < 0;
    };
}

using image_range = std::pair<QList<scanned_image>::iterator, QList<scanned_image>::iterator>;

// 数量较多时逐级二分成四段并行排序，结果与整体排序一致，不需要额外缓冲区。
void sort_images(QThreadPool& pool, const image_range& all, const QLocale& locale, bool descending)
{
    if (pool.maxThreadCount() == 1 || all.second - all.first < 2 * kEmitBatchSize)
    {
        std::sort(all.first, all.second, image_order(locale, descending));
        return;
    }
    const auto split = [&](const image_range& range)
    {
        const auto middle = range.first + (range.second - range.first) / 2;
        std::nth_element(range.first, middle, range.second, image_order(locale, descending));
        return std::pair(image_range(range.first, middle), image_range(middle, range.second));
    };
    const auto [low, high] = split(all);
    std::array halves = {std::pair(low, image_range()), std::pair(high, image_range())};
    QtConcurrent::blockingMap(&pool, halves.begin(), halves.end(), [&](auto& half) { half = split(half.first); });
    std::array parts = {halves[0].first, halves[0].second, halves[1].first, halves[1].second};
    QtConcurrent::blockingMap(&pool, parts.begin(), parts.end(), [&](const image_range& range)
    {
        std::sort(range.first, range.second, image_order(locale, descending));
    });
}

#ifdef Q_OS_UNIX
file_stamp make_stamp(const struct stat& info)
{
#ifdef Q_OS_DARWIN
    const auto& modified = info.st_mtimespec;
    const auto& changed = info.st_ctimespec;
#else
    const auto& modified = info.st_mtim;
    const auto& changed = info.st_ctim;
#endif
    return {static_cast<quint64>(info.st_dev), static_cast<quint64>(info.st_ino), info.st_size,
            modified.tv_sec, changed.tv_sec,
            static_cast<quint32>(modified.tv_nsec), static_cast<quint32>(changed.tv_nsec)};
}
#endif

file_stamp read_stamp(const QString& path)
{
#ifdef Q_OS_UNIX
    struct stat info{};
    return stat(QFile::encodeName(path).constData(), &info) == 0 ? make_stamp(info) : file_stamp{};
#else
    Q_UNUSED(path);
    return {};
#endif
}

file_stamp read_stamp(const QFile& file)
{
#ifdef Q_OS_UNIX
    struct stat info{};
    return fstat(file.handle(), &info) == 0 ? make_stamp(info) : file_stamp{};
#else
    // 其他平台拿不到可靠的变更时间，不复用。
    Q_UNUSED(file);
    return {};
#endif
}

// 文件系统时间精度有限，刚写过的文件可能在同一时刻再次变化而时间不变，暂不复用。
bool is_settled(const file_stamp& stamp, qint64 scan_start_seconds)
{
    constexpr qint64 kSettleSeconds = 2;
    return stamp.bytes >= 0 &&
           std::max(stamp.modified_seconds, stamp.changed_seconds) <= scan_start_seconds - kSettleSeconds;
}

// stamp 取自读取前的同一文件句柄，读取期间的改动会在下次扫描时被发现。
QSize read_image_size(const QString& path, file_stamp& stamp, image_pipeline* pipeline)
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
    stamp = read_stamp(file);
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
    const image_version version{stamp.bytes, stamp.modified_seconds, stamp.modified_nanos};
    const auto orientation = pipeline ? pipeline->inspect(reader, path, version).orientation : read_orientation(reader, path);
    if (orientation.swaps_axes)
    {
        size.transpose();
    }
    return size;
}
}

file_scanner::file_scanner(QString store_path, QObject* parent, std::shared_ptr<image_pipeline> pipeline)
    : QObject(parent), pipeline_(std::move(pipeline)), store_path_(std::move(store_path)) {}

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
    const qint64 scan_start_seconds = QDateTime::currentSecsSinceEpoch();

    // 自行判断后缀，QDirIterator 的名称过滤会逐个文件匹配多个正则表达式。
    QDirIterator it(dir_path, QDir::Files, QDirIterator::Subdirectories);
    QList<scanned_image> scanned_images;

    QThreadPool pool;
    pool.setMaxThreadCount(std::clamp(QThread::idealThreadCount(), 1, 4));
    const image_size_store store(store_path_);
    const qsizetype saved_records = store_loaded_ ? 0 : store.record_count(kMaxKnownSizes);
    QFuture<QHash<quint64, known_size>> saved_sizes;

    while (it.hasNext())
    {
        if (session_id != scan_generation_)
        {
            break;
        }

        QString file_path = it.next();
#ifdef Q_OS_MACOS
        if (file_path.indexOf("/.", dir_path.size() - 1) >= 0) { continue; }
#endif
        const qsizetype name_offset = file_path.lastIndexOf('/') + 1;
        if (!is_image_name(QStringView(file_path).sliced(name_offset))) { continue; }
        qint64 value = 0;
        if (sort_mode == kSortByModifiedTime) { value = modified_msecs(it.fileInfo()); }
        if (sort_mode == kSortByFileSize) { value = it.fileInfo().size(); }
        scanned_images.append({std::move(file_path), name_offset, value, {}});
        // 图片数足够时立即在后台载入，与枚举同时进行，不推迟首批图片。
        if (!store_loaded_ && worth_loading(saved_records, scanned_images.size()))
        {
            store_loaded_ = true;
            if (saved_records > 0) { saved_sizes = QtConcurrent::run(&pool, [store]() { return store.load(kMaxKnownSizes); }); }
        }
    }
    // 扫描已取消也要并入，否则之后不会再载入。
    const auto take_saved_sizes = [&]()
    {
        if (saved_sizes.isValid()) { merge_saved_sizes(saved_sizes.takeResult()); }
    };

    QLocale locale = QLocale().collation();
    if (locale.language() == QLocale::C) { locale = QLocale(QLocale::English); }
    if (sort_mode == kSortByName && session_id == scan_generation_)
    {
        prepare_name_keys(pool, scanned_images, locale, scan_generation_, session_id);
    }
    if (session_id != scan_generation_)
    {
        take_saved_sizes();
        return;
    }

    const auto less = image_order(locale, descending);
    const auto first_end = scanned_images.begin() + std::min(kEmitBatchSize, scanned_images.size());
    if (first_end != scanned_images.end())
    {
        std::nth_element(scanned_images.begin(), first_end, scanned_images.end(), less);
    }
    std::sort(scanned_images.begin(), first_end, less);
    take_saved_sizes();

    if (session_id != scan_generation_)
    {
        return;
    }
    emit scan_prepared(scanned_images.size(), session_id);

    // 各线程只读 known_sizes_，本线程在两批之间写入。
    const auto read_size = [this, session_id](pending_image& image)
    {
        if (session_id != scan_generation_) { return; }
        image.key = path_key(image.meta.path);
        const auto known = known_sizes_.constFind(image.key);
        if (known != known_sizes_.cend() && known->stamp == read_stamp(image.meta.path))
        {
            image.stamp = known->stamp;
            image.meta.original_size = known->size;
            image.reused = true;
            return;
        }
        image.meta.original_size = read_image_size(image.meta.path, image.stamp, pipeline_.get());
    };

    int total_count = 0;
    QList<pending_image> pending;
    pending.reserve(kEmitBatchSize);
    // 记录已满时暂存新读到的尺寸，完整扫描后替换本次没有扫描到的记录。
    std::vector<std::pair<quint64, known_size>> overflow;
    qsizetype current = 0;
    const quint32 scan = ++scan_count_;
    const auto remember = [&](const pending_image& image)
    {
        const auto known = known_sizes_.find(image.key);
        if (known != known_sizes_.end())
        {
            if (known->last_scan != scan) { ++current; }
            *known = {image.stamp, image.meta.original_size, scan};
        }
        else if (known_sizes_.size() < kMaxKnownSizes)
        {
            known_sizes_.insert(image.key, {image.stamp, image.meta.original_size, scan});
            ++current;
        }
        else if (current + static_cast<qsizetype>(overflow.size()) < kMaxKnownSizes)
        {
            overflow.push_back({image.key, {image.stamp, image.meta.original_size, scan}});
        }
    };

    for (qsizetype i = 0; i < scanned_images.size(); i += kEmitBatchSize)
    {
        if (session_id != scan_generation_)
        {
            break;
        }

        if (i == kEmitBatchSize)
        {
            sort_images(pool, {first_end, scanned_images.end()}, locale, descending);
        }
        qsizetype end = std::min(i + kEmitBatchSize, scanned_images.size());
        for (qsizetype j = i; j < end; ++j)
        {
            auto& item = scanned_images[j];
            item.name_key.reset();
            pending.append(pending_image{{std::move(item.path), {}}, {}});
        }
        if (pending.size() == kEmitBatchSize && pool.maxThreadCount() > 1)
        {
            QtConcurrent::blockingMap(&pool, pending, read_size);
        }
        else
        {
            for (auto& image : pending) { read_size(image); }
        }
        QList<image_meta> batch;
        batch.reserve(pending.size());
        for (const auto& image : std::as_const(pending))
        {
            if (!image.meta.original_size.isValid()) { continue; }
            batch.append(image.meta);
            if (!image.reused && !is_settled(image.stamp, scan_start_seconds)) { continue; }
            remember(image);
            // 多保留一个键表示下次需要全量保存，避免冷启动时复制整份键表。
            if (!image.reused && !store_path_.isEmpty() && changed_keys_.size() <= image_size_store::kMaxUpdates)
            {
                changed_keys_.append(image.key);
            }
        }

        if (!batch.isEmpty() && session_id == scan_generation_)
        {
            total_count += static_cast<int>(batch.size());
            emit images_scanned_batch(batch, session_id);
        }
        pending.clear();
    }

    if (session_id == scan_generation_)
    {
        emit scan_finished(total_count, timer.elapsed(), session_id);
    }

    // 其他目录和已删除文件的记录让位；中途取消时保留原有记录。
    if (session_id != scan_generation_) { return; }
    if (!overflow.empty())
    {
        known_sizes_.removeIf([scan](const auto& known) { return known.value().last_scan != scan; });
    }
    for (const auto& [key, known] : overflow)
    {
        if (known_sizes_.size() >= kMaxKnownSizes) { break; }
        known_sizes_.insert(key, known);
    }
    // 其他实例可能已写入更多记录，重新读取条数。
    if (!changed_keys_.isEmpty() &&
        worth_loading(store.record_count(kMaxKnownSizes), scanned_images.size()))
    {
        // 切换文件夹或退出时不再等待其他实例。
        const auto cancelled = [this, session_id]() { return session_id != scan_generation_; };
        if (store.save(known_sizes_, kMaxKnownSizes, cancelled, changed_keys_)) { changed_keys_.clear(); }
    }
}

int file_scanner::stop_scan() { return ++scan_generation_; }

void file_scanner::merge_saved_sizes(QHash<quint64, known_size> saved)
{
    if (known_sizes_.isEmpty())
    {
        known_sizes_ = std::move(saved);
        return;
    }
    for (auto it = saved.cbegin(); it != saved.cend() && known_sizes_.size() < kMaxKnownSizes; ++it)
    {
        if (!known_sizes_.contains(it.key())) { known_sizes_.insert(it.key(), it.value()); }
    }
}

void file_scanner::clear_known_sizes()
{
    known_sizes_ = {};
    changed_keys_.clear();
    // 文件删除失败时也不再读回旧记录。
    store_loaded_ = true;
    image_size_store(store_path_).clear();
}
