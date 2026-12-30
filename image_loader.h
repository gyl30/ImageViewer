#ifndef IMAGE_VIEWER_IMAGE_LOADER_H
#define IMAGE_VIEWER_IMAGE_LOADER_H

#include <QObject>
#include <QImage>
#include <QCache>
#include <QHash>
#include <QThreadPool>
#include <QList>
#include <QSize>
#include <QMutex>
#include <QString>
#include <atomic>
#include <memory>
#include <QElapsedTimer>
#include <QTimer>
#include "common_types.h"
#include "thumbnail_disk_cache.h"
#include "thumbnail_decode.h"

class image_loader : public QObject
{
    Q_OBJECT
    friend class performance_probe;
    friend class correctness_test;

   public:
    enum class thumbnail_source { memory, disk, decoded, failed };
    Q_ENUM(thumbnail_source)
    explicit image_loader(QObject* parent = nullptr, std::shared_ptr<image_pipeline> pipeline = {});
    ~image_loader() override;

   public slots:
    void stop();
    void request_thumbnails(const QList<load_task>& tasks);
    void cancel_thumbnails(const QList<QString>& paths);
    void prioritize_thumbnails(const QList<quint64>& ids);
    void clear_all();
    void clear_cache();

   signals:
    void stage_sample(QString stage, qint64 nanoseconds);
    void thumbnail_preview(const load_task& task, const QImage& image);
    void thumbnail_started(quint64 id, int session_id);
    void thumbnail_loaded(quint64 id, QString path, QImage image, int session_id, thumbnail_source source,
                          image_version version = {}, QRect clip = {});

   private:
    struct decode_job
    {
        load_task task;
        image_version version;
        QString cache_key;
        qint64 cost = -1;
        quint64 cache_generation = 0;
        bool cancelled = false;
        int bypasses = 0;
        QElapsedTimer waiting;
        qint64 queue_ns = 0;
        std::shared_ptr<std::atomic_bool> interrupted;
        quint64 probe = 0;
        bool ready = false;
        thumbnail_source source = thumbnail_source::failed;
        thumbnail_pass pass = thumbnail_pass::normal;
        qint64 fallback_cost = 0;
        bool composed = false;
    };

    // 须持有 mutex_ 时调用。
    void schedule_load();
    [[nodiscard]] bool has_decode_budget(qint64 cost) const;
    bool shares_rows(const decode_job& job) const;
    void load_next();
    [[nodiscard]] QString disk_cache_path(const load_task& task, image_version version) const;
    void start_probe(decode_job& job);
    void finish_probe(const decode_job& job, const QImage& disk_image);
    void remember(const decode_job& job, const QImage& image);
    void flush_writes();
    void start_decode(const decode_job& job);
    void finish_decode(const QString& cache_key, const QImage& image, bool jpeg);

   private:
    std::shared_ptr<image_pipeline> pipeline_;
    QElapsedTimer last_band_cancel_;
    int resume_delay_ms_ = 0;
    QTimer resume_bands_{this};
    QElapsedTimer budget_age_;
    qint64 decode_budget_ = 0;
    QThreadPool probe_pool_{this};
    quint64 next_probe_ = 0;
    int probing_ = 0;
    QThreadPool decode_pool_;
    QHash<QString, decode_job> decoding_;
    QCache<QString, QImage> cache_;
    struct recent_thumbnail
    {
        image_version version;
        QString key;
        QSize original;
        QSize target;
        QRect clip;
    };
    QCache<QString, recent_thumbnail> recent_{256};
    // 每次清空缓存时递增，只在本对象所在线程访问。
    quint64 cache_generation_ = 0;
    QList<decode_job> task_queue_;
    const QString disk_cache_dir_;
    thumbnail_disk_cache disk_cache_;
    QTimer retry_writes_{this};
    QList<QPair<QString, bool>> pending_writes_;

    QMutex mutex_;
    bool is_loading_ = false;
    bool load_scheduled_ = false;
    std::atomic<bool> abort_;
};

#endif
