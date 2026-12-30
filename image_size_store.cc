#include "image_size_store.h"
#include <algorithm>
#include <type_traits>
#include <vector>
#include <QDeadlineTimer>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QLockFile>
#include <QSaveFile>
#include <zlib.h>

namespace
{
// 其他实例通常几十毫秒内写完；写入在扫描结果交付之后，不推迟显示。
constexpr int kLockWaitMs = 1000;
constexpr int kLockPollMs = 20;
// 按本机字节序保存；字节序不同的机器读到的魔数不符，会当作没有记录。
constexpr quint64 kMagic = 0x3230455A49535649;

struct store_header
{
    quint64 magic;
    quint32 count;
    quint32 checksum;
};

struct store_record
{
    quint64 key;
    file_stamp stamp;
    qint32 width;
    qint32 height;
};
static_assert(sizeof(store_record) == 64 && std::is_trivially_copyable_v<store_record>);

quint32 checksum_of(const char* data, qint64 bytes)
{
    return static_cast<quint32>(crc32(0, reinterpret_cast<const Bytef*>(data), static_cast<uInt>(bytes)));
}

// 目录不存在或不可写时立即返回 false。
bool acquire(QLockFile& lock, const std::function<bool()>& cancelled)
{
    const QDeadlineTimer deadline(kLockWaitMs);
    while (!lock.tryLock(kLockPollMs))
    {
        if (lock.error() != QLockFile::LockFailedError || deadline.hasExpired() || cancelled()) { return false; }
    }
    return true;
}

// 打开文件并校验文件头与长度，成功后读取位置停在第一条记录。
bool open_records(QFile& file, store_header& header, qsizetype limit, quint64 magic = kMagic)
{
    return QFileInfo(file.fileName()).isFile() && file.open(QIODevice::ReadOnly) &&
           file.read(reinterpret_cast<char*>(&header), sizeof(header)) == sizeof(header) &&
           header.magic == magic && header.count <= limit &&
           file.size() == static_cast<qint64>(sizeof(header) + header.count * sizeof(store_record));
}

std::vector<store_record> read_records(QFile& file, const store_header& header)
{
    const auto bytes = static_cast<qint64>(header.count * sizeof(store_record));
    std::vector<store_record> records(header.count);
    auto* data = reinterpret_cast<char*>(records.data());
    if (file.read(data, bytes) != bytes || checksum_of(data, bytes) != header.checksum) { return {}; }
    return records;
}

bool write_records(const QString& path, quint64 magic, const std::vector<store_record>& records)
{
    const auto* data = reinterpret_cast<const char*>(records.data());
    const qint64 bytes = records.size() * sizeof(store_record);
    const store_header header{magic, static_cast<quint32>(records.size()), checksum_of(data, bytes)};
    QSaveFile file(path);
    return file.open(QIODevice::WriteOnly) && file.setPermissions(QFile::ReadOwner | QFile::WriteOwner) &&
           file.write(reinterpret_cast<const char*>(&header), sizeof(header)) == sizeof(header) &&
           file.write(data, bytes) == bytes && file.commit();
}

// 用主文件的长度和校验和绑定增量。合并后即使来不及删除增量，也不会覆盖新记录。
quint64 delta_magic(const store_header& base)
{
    return (quint64{base.count} << 32) | base.checksum;
}

using size_map = QHash<quint64, known_size>;

size_map read_updates(const QString& path, const store_header& base)
{
    QFile file(path);
    store_header header{};
    if (!open_records(file, header, image_size_store::kMaxUpdates, delta_magic(base))) { return {}; }
    size_map updates;
    for (const auto& record : read_records(file, header))
    {
        const QSize size(record.width, record.height);
        if (!size.isEmpty()) { updates.insert(record.key, {record.stamp, size}); }
    }
    return updates;
}

void append_records(std::vector<store_record>& records, const size_map& sizes, qsizetype limit, const size_map& skip = {})
{
    for (auto it = sizes.cbegin(); it != sizes.cend() && qsizetype(records.size()) < limit; ++it)
    {
        if (skip.contains(it.key())) { continue; }
        records.push_back({it.key(), it->stamp, it->size.width(), it->size.height()});
    }
}
}

qsizetype image_size_store::record_count(qsizetype limit) const
{
    QFile file(path_);
    store_header header{};
    return open_records(file, header, limit) ? header.count : 0;
}

QHash<quint64, known_size> image_size_store::load(qsizetype limit) const
{
    QFile file(path_);
    store_header header{};
    if (!open_records(file, header, limit)) { return {}; }
    const auto records = read_records(file, header);
    if (records.empty()) { return {}; }
    const auto updates = read_updates(path_ + ".delta", header);
    size_map sizes;
    const bool at_capacity = header.count + updates.size() > limit;
    sizes.reserve(std::min<qsizetype>(limit, header.count + updates.size()));
    for (const auto& record : records)
    {
        if (at_capacity)
        {
            if (sizes.size() + updates.size() >= limit) { break; }
            if (updates.contains(record.key)) { continue; }
        }
        const QSize size(record.width, record.height);
        if (!size.isEmpty()) { sizes.insert(record.key, {record.stamp, size}); }
    }
    sizes.insert(updates);
    return sizes;
}

bool image_size_store::save(const size_map& sizes, qsizetype limit, const std::function<bool()>& cancelled,
                            const QList<quint64>& changed) const
{
    if (limit <= 0 || path_.isEmpty() || !QDir().mkpath(QFileInfo(path_).path())) { return false; }
    QLockFile lock(path_ + ".lock");
    if (!acquire(lock, cancelled)) { return false; }

    const auto delta_path = path_ + ".delta";
    QFile file(path_);
    store_header base{};
    const bool opened = open_records(file, base, limit);
    auto updates = opened ? read_updates(delta_path, base) : size_map{};
    const bool incremental = opened && base.count >= 4 * kMaxUpdates && sizes.size() >= base.count &&
                             !changed.isEmpty() && changed.size() <= kMaxUpdates;
    if (incremental)
    {
        for (const auto key : changed)
        {
            const auto it = sizes.constFind(key);
            if (it != sizes.cend()) { updates.insert(key, *it); }
        }
        if (updates.size() <= kMaxUpdates)
        {
            std::vector<store_record> delta;
            append_records(delta, updates, limit);
            return !cancelled() && write_records(delta_path, delta_magic(base), delta);
        }
    }

    // 全量保存时本进程的记录优先。增量写满时，其他实例的更新比内存中的旧快照新。
    auto records = opened ? read_records(file, base) : std::vector<store_record>{};
    file.close();
    if (records.empty()) { updates.clear(); }
    if (!incremental) { updates.removeIf([&sizes](const auto& it) { return sizes.contains(it.key()); }); }
    records.erase(std::remove_if(records.begin(), records.end(), [&](const store_record& record)
    {
        return sizes.contains(record.key) || updates.contains(record.key);
    }), records.end());
    const auto overlap = incremental ? std::count_if(updates.keyBegin(), updates.keyEnd(),
                                                      [&sizes](quint64 key) { return sizes.contains(key); }) : 0;
    const auto room = std::max<qsizetype>(0, limit - sizes.size() - updates.size() + overlap);
    if (qsizetype(records.size()) > room) { records.resize(room); }
    records.reserve(std::min<qsizetype>(limit, qsizetype(records.size()) + sizes.size() + updates.size()));
    if (incremental) { append_records(records, updates, limit); }
    append_records(records, sizes, limit, updates);
    if (!incremental) { append_records(records, updates, limit); }
    if (cancelled() || !write_records(path_, kMagic, records)) { return false; }
    QFile::remove(delta_path);
    return true;
}

void image_size_store::clear() const
{
    if (path_.isEmpty()) { return; }
    // 取得锁后再删除，避免其他实例把合并前读到的旧记录写回；取不到锁也仍然删除。
    QLockFile lock(path_ + ".lock");
    acquire(lock, []() { return false; });
    QFile::remove(path_);
    QFile::remove(path_ + ".delta");
}
