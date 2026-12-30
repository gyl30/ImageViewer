#ifndef FILE_SCANNER_H
#define FILE_SCANNER_H

#include <QHash>
#include <QObject>
#include <QList>
#include <algorithm>
#include <atomic>
#include <memory>
#include "common_types.h"

class image_pipeline;

Q_DECLARE_METATYPE(QList<image_meta>)

// 判断文件自上次读取后是否变化。比较变更时间，权限变化或保留修改时间的覆盖也会使记录失效。
struct file_stamp
{
    quint64 device = 0;
    quint64 inode = 0;
    qint64 bytes = -1;
    qint64 modified_seconds = 0;
    qint64 changed_seconds = 0;
    quint32 modified_nanos = 0;
    quint32 changed_nanos = 0;

    bool operator==(const file_stamp& other) const
    {
        return device == other.device && inode == other.inode && bytes == other.bytes &&
               modified_seconds == other.modified_seconds && modified_nanos == other.modified_nanos &&
               changed_seconds == other.changed_seconds && changed_nanos == other.changed_nanos;
    }
};

struct known_size
{
    file_stamp stamp;
    QSize size;
    quint32 last_scan = 0;
};

class file_scanner : public QObject
{
    Q_OBJECT
    friend class gallery_test;

   public:
    // store_path 为空时只在内存中记住尺寸。
    explicit file_scanner(QString store_path = {}, QObject* parent = nullptr, std::shared_ptr<image_pipeline> pipeline = {});
    ~file_scanner() override;

   public slots:
    void start_scan(const QString& dir_path, int session_id, int sort_mode, bool descending);
    int stop_scan();
    // 须在执行 start_scan 的线程调用，因此不会与扫描同时进行。
    void clear_known_sizes();

   signals:
    void scan_prepared(qsizetype count, int session_id);
    void scan_failed(QString message, int session_id);
    void images_scanned_batch(QList<image_meta> batch, int session_id);
    void scan_finished(int total_count, qint64 duration_ms, int session_id);

   private:
    std::shared_ptr<image_pipeline> pipeline_;
    // 每条记录只含路径哈希而不含路径，满额约占 20 MiB。
    // 哈希冲突时 file_stamp 中的设备与 inode 仍能区分不同文件。
    static quint64 path_key(const QString& path) { return qHash(path, 0); }

    static constexpr qsizetype kMaxKnownSizes = 1 << 18;
    // 载入或重写一条已保存记录的开销约为读取一张图片尺寸的几十分之一。
    // 已保存的记录超过图片数的这一倍数时，不为小图库载入和重写整份文件。
    static constexpr qsizetype kMaxRecordsPerImage = 16;
    static constexpr qsizetype kMinCountedImages = 2048;

    static bool worth_loading(qsizetype records, qsizetype images)
    {
        return records <= std::max(images, kMinCountedImages) * kMaxRecordsPerImage;
    }
    // 本进程已读到的记录优先。
    void merge_saved_sizes(QHash<quint64, known_size> saved);

    std::atomic<int> scan_generation_{0};
    // 只由执行 start_scan 的线程改写，条数有上限。
    QHash<quint64, known_size> known_sizes_;
    quint32 scan_count_ = 0;
    // 有尚未写入磁盘的记录；写入被放弃或推迟时留待以后的完整扫描重试。
    QList<quint64> changed_keys_;
    const QString store_path_;
    // 磁盘记录已并入内存，或已清空而不应再载入。
    bool store_loaded_ = store_path_.isEmpty();
};

#endif
