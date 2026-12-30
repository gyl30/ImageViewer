#ifndef IMAGE_SIZE_STORE_H
#define IMAGE_SIZE_STORE_H

#include <functional>
#include <QHash>
#include <QString>
#include "file_scanner.h"

// 把图片尺寸记录保存到磁盘，供下次启动复用。只含路径哈希、文件标识、时间戳与尺寸，不含路径。
// 整体校验、原子替换；损坏、截断或版本不符时视为没有记录。路径为空时不读写磁盘。
class image_size_store
{
   public:
    static constexpr qsizetype kMaxUpdates = 1024;

    explicit image_size_store(QString path) : path_(std::move(path)) {}

    // 只读文件头；没有可用记录时返回 0。
    [[nodiscard]] qsizetype record_count(qsizetype limit) const;
    [[nodiscard]] QHash<quint64, known_size> load(qsizetype limit) const;
    // 与其他进程已写入的记录合并。无法取得写入锁或等待期间 cancelled 返回 true 时放弃，返回 false。
    // 可提供自上次保存以来有变化的键，超过 kMaxUpdates 或未提供时合并整份记录。
    bool save(const QHash<quint64, known_size>& sizes, qsizetype limit, const std::function<bool()>& cancelled,
              const QList<quint64>& changed = {}) const;
    void clear() const;

   private:
    QString path_;
};

#endif
