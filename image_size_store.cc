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
bool open_records(QFile& file, store_header& header, qsizetype limit)
{
    return QFileInfo(file.fileName()).isFile() && file.open(QIODevice::ReadOnly) &&
           file.read(reinterpret_cast<char*>(&header), sizeof(header)) == sizeof(header) &&
           header.magic == kMagic && header.count <= limit &&
           file.size() == static_cast<qint64>(sizeof(header) + header.count * sizeof(store_record));
}

std::vector<store_record> read_records(const QString& path, qsizetype limit)
{
    QFile file(path);
    store_header header{};
    if (!open_records(file, header, limit)) { return {}; }
    const auto bytes = static_cast<qint64>(header.count * sizeof(store_record));
    std::vector<store_record> records(header.count);
    auto* data = reinterpret_cast<char*>(records.data());
    if (file.read(data, bytes) != bytes || checksum_of(data, bytes) != header.checksum) { return {}; }
    return records;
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
    QHash<quint64, known_size> sizes;
    const auto records = read_records(path_, limit);
    sizes.reserve(static_cast<qsizetype>(records.size()));
    for (const auto& record : records)
    {
        const QSize size(record.width, record.height);
        if (!size.isEmpty()) { sizes.insert(record.key, {record.stamp, size}); }
    }
    return sizes;
}

bool image_size_store::save(const QHash<quint64, known_size>& sizes, qsizetype limit,
                            const std::function<bool()>& cancelled) const
{
    if (path_.isEmpty() || !QDir().mkpath(QFileInfo(path_).path())) { return false; }
    QLockFile lock(path_ + ".lock");
    if (!acquire(lock, cancelled)) { return false; }

    // 本进程的记录优先，其余名额留给已保存的记录。
    auto records = read_records(path_, limit);
    records.erase(std::remove_if(records.begin(), records.end(),
                                 [&sizes](const store_record& record) { return sizes.contains(record.key); }),
                  records.end());
    const auto room = static_cast<size_t>(std::max<qsizetype>(0, limit - sizes.size()));
    if (records.size() > room) { records.resize(room); }
    records.reserve(records.size() + static_cast<size_t>(sizes.size()));
    for (auto it = sizes.cbegin(); it != sizes.cend(); ++it)
    {
        records.push_back({it.key(), it->stamp, it->size.width(), it->size.height()});
    }

    const auto* data = reinterpret_cast<const char*>(records.data());
    const qint64 bytes = records.size() * sizeof(store_record);
    const store_header header{kMagic, static_cast<quint32>(records.size()), checksum_of(data, bytes)};
    QSaveFile file(path_);
    return file.open(QIODevice::WriteOnly) && file.setPermissions(QFile::ReadOwner | QFile::WriteOwner) &&
           file.write(reinterpret_cast<const char*>(&header), sizeof(header)) == sizeof(header) &&
           file.write(data, bytes) == bytes && file.commit();
}

void image_size_store::clear() const
{
    if (path_.isEmpty()) { return; }
    // 取得锁后再删除，避免其他实例把合并前读到的旧记录写回；取不到锁也仍然删除。
    QLockFile lock(path_ + ".lock");
    acquire(lock, []() { return false; });
    QFile::remove(path_);
}
