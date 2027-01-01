#ifndef IMAGE_PIPELINE_H
#define IMAGE_PIPELINE_H

#include <QCache>
#include <QImage>
#include <QMutex>
#include <QWaitCondition>
#include <atomic>
#include <functional>
#include <memory>
#include <optional>
#include "capture_info.h"
#include "common_types.h"
#ifdef IMAGEVIEWER_JPEG_BANDS
#include "jpeg_band.h"
#include "jpeg_rows.h"
#include "jpeg_spectral.h"
#endif

class image_file;

struct image_header
{
    image_version version;
    QSize size;
    QByteArray format;
    image_orientation orientation{};
    int pixel_bytes = 0;
    bool can_clip = false;
    std::optional<jpeg_layout> jpeg;
};

// 同一窗口的扫描、图库和预览共享。只在工作线程读像素，不持有 QPixmap。
class image_pipeline
{
   public:
#ifdef IMAGEVIEWER_JPEG_BANDS
    jpeg_rows rows;
    jpeg_band_cache bands;
    jpeg_spectral_cache spectral;
#endif
    image_header inspect(QImageReader& reader, const QString& path, image_version version);
    [[nodiscard]] image_header cached_header(const QString& path, image_version version) const;
    image_header header(const QString& path, image_version version);
    void clear();
    [[nodiscard]] qint64 retained_bytes() const;
    static bool can_prepare(QSize size, qint64 file_bytes);
    void prepare_selection(const QString& path, const std::function<bool()>& cancelled);
    enum class purpose { thumbnail, preview, selection, overview_only };
    QImage read_pixels(QImageReader& reader, image_file& file, image_version version, purpose use,
                       int* spectral_scan = nullptr);
    [[nodiscard]] qint64 preview_bytes() const { return preview_bytes_.load(); }

   private:
    struct pixel_read
    {
        QString path;
        image_version version;
        QSize size;
        QByteArray format;
        QWaitCondition finished;
        bool done = false;
        QImage image;
        int spectral_scan = 0;
    };

    mutable QMutex mutex_;
    std::shared_ptr<pixel_read> prepared_;
    QCache<QString, image_header> headers_{2048};
    QList<std::shared_ptr<pixel_read>> reads_;
    std::atomic<qint64> preview_bytes_{0};
};

#endif
