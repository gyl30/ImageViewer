#ifndef IMAGE_VIEWER_THUMBNAIL_DISK_CACHE_H
#define IMAGE_VIEWER_THUMBNAIL_DISK_CACHE_H

#include <QImage>
#include <QMutex>
#include <QSemaphore>
#include <QString>
#include <QThreadPool>
#include <atomic>

// 在后台编码并写入缩略图；析构时写完已提交的内容。
// 待写像素有上限，超出时由调用方稍后重试。达到或超过上限的单张图片会独占全部预算，实际占用可能高于上限。
class thumbnail_disk_cache
{
    friend class correctness_test;

   public:
    explicit thumbnail_disk_cache(const QString& directory);
    ~thumbnail_disk_cache();

    [[nodiscard]] bool try_store(const QString& path, const QImage& image, bool jpeg);
    [[nodiscard]] qint64 pending_bytes() const;
    void trim_later();
    // 不得与 store 并发调用。返回后，此前提交的缩略图不会再写入。
    void clear();

   private:
    void write(const QString& path, const QByteArray& encoded);
    void trim();

    const QString directory_;
    QMutex mutex_;
    // 首次写入或 trim_later 先扫描目录得到计数，两者先后不影响淘汰结果。
    bool counted_ = false;
    qint64 bytes_ = 0;
    qsizetype files_ = 0;
    QSemaphore budget_;
    std::atomic<bool> discard_{false};
    QThreadPool pool_;
};

#endif
