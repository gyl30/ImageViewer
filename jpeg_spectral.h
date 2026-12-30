#ifndef IMAGE_VIEWER_JPEG_SPECTRAL_H
#define IMAGE_VIEWER_JPEG_SPECTRAL_H

#include <functional>
#include <QCache>
#include <QImage>
#include <QMutex>
#include "common_types.h"

class image_file;

// 只接收一次 DC、互不重叠的 AC 扫描。每次借出整个会话，避免并发推进同一组扫描。
class jpeg_spectral_cache
{
   public:
    jpeg_spectral_cache();
    ~jpeg_spectral_cache();
    QImage read(image_file& file, const load_task& task, image_version version, int first_scan,
                const std::function<void(const QImage&)>& preview = {});
    void clear();
    qsizetype bytes() const;

   private:
    struct session;
    mutable QMutex mutex_;
    QCache<QString, session> entries_;
    struct scan_map
    {
        image_version version;
        QList<int> ends;
    };
    QCache<QString, scan_map> indexes_{256};
    quint64 generation_ = 0;
};

#endif
