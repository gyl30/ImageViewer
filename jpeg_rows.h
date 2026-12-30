#ifndef IMAGE_VIEWER_JPEG_ROWS_H
#define IMAGE_VIEWER_JPEG_ROWS_H

#include "common_types.h"
#include <QCache>
#include <QImage>
#include <QMutex>
#include <functional>

// 保存 libjpeg 原生缩放后的完整行，拼接后仅对交付结果做一次平滑缩放。
class jpeg_rows
{
   public:
    QImage read(const load_task& task, image_version version, const std::function<QImage(const load_task&)>& decode);
    void remember_thumbnail(const load_task& task, image_version version, const QString& key);
    QImage compose(const load_task& task, image_version version, QImage (*read)(const QString&, const QSize&));
    void clear();
    qsizetype bytes() const;

   private:
    struct band
    {
        QString path;
        image_version version;
        QSize size;
        int divisor;
        QRect clip;
        QImage pixels;
    };
    struct thumbnail
    {
        image_version version;
        QString key;
        QSize original;
        QSize target;
        QRect clip;
    };
    QCache<QString, QList<thumbnail>> ranges_{128};
    mutable QMutex mutex_;
    QList<band> bands_;
    qsizetype bytes_ = 0;
    quint64 generation_ = 0;
};

#endif
