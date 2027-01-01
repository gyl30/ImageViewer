#ifndef IMAGE_VIEWER_JPEG_BAND_H
#define IMAGE_VIEWER_JPEG_BAND_H

#include <QCache>
#include <QImage>
#include <QMutex>
#include "common_types.h"
#include "capture_info.h"

class image_file;

class jpeg_band_cache
{
   public:
    jpeg_band_cache();
    ~jpeg_band_cache();
    QImage read(image_file& file, const load_task& task, image_version version, const jpeg_layout& layout);
    static QImage overview(image_file& file, QSize size, image_version version, const jpeg_layout& layout);
    void clear();
    qsizetype bytes() const;

   private:
    struct decoder;
    struct restart_index
    {
        image_version version;
        QList<int> offsets;
    };
    QCache<QString, restart_index> indexes_{256 * 1024};
    mutable QMutex mutex_;
    QCache<QString, decoder> entries_;
    quint64 generation_ = 0;
};

#endif
