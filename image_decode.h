#ifndef IMAGE_DECODE_H
#define IMAGE_DECODE_H

#include <QCache>
#include <QFile>
#include <QFileInfo>
#include <QImage>
#include <QPixmap>
#include <QString>
#include <QTransform>
#include <functional>
#include <optional>
#include <utility>
#include "common_types.h"
#include "capture_info.h"

class QImageReader;
class image_pipeline;

class image_file final : public QFile
{
   public:
    image_file(const QString& path, std::function<bool()> cancelled) : QFile(path), cancelled_(std::move(cancelled)) {}

    bool cancelled() const { return cancelled_ && cancelled_(); }

   protected:
    qint64 readData(char* data, qint64 size) override;

   private:
    std::function<bool()> cancelled_;
};

struct jpeg_tile_source
{
    QTransform correction;
    int spectral_scan = 0;
    QList<int> scan_ends{};
};

struct preview_result
{
    explicit preview_result(const QString& path) : source(path), version(image_version::read(path)) {}
    // overview 非空时，可分块读取的大幅 JPEG 只按它解码底图，不受 viewport 影响。
    void decode(QSize viewport, qsizetype budget, const std::function<bool()>& cancelled, QSize overview = {}, image_pipeline* pipeline = nullptr);
    [[nodiscard]] bool is_current() const;

    enum class playback { still, detect, animated };
    playback mode = playback::still;
    capture_info metadata;
    QByteArray format;
    QSize source_size;
    QFileInfo source;
    image_version version;
    QImage image;
    QSize original_size;
    // 有值时图像是底图，细节可按区域读取。
    std::optional<jpeg_tile_source> tile_source;
    QString status;
    QString error;
};

struct preview_frame
{
    explicit preview_frame(preview_result&& result);

    QString path;
    image_version version;
    QString status;
    QSize original_size;
    std::optional<jpeg_tile_source> tile_source;
    qsizetype decoded_bytes;
    QPixmap pixmap;
};

class preview_cache
{
   public:
    explicit preview_cache(qsizetype bytes) : entries_(bytes) {}
    [[nodiscard]] const preview_frame* find(const QString& path);
    [[nodiscard]] bool contains(const QString& path) const { return entries_.contains(path); }
    void insert_decoded(const preview_frame& frame);
    // 为即将进行的解码让出空间，淘汰最久未用的图片，之后仍可用满总额。
    void make_room(qsizetype bytes);
    bool keep_only(const QString& path, qsizetype budget);
    void clear() { entries_.clear(); }

   private:
    struct cached_frame final : preview_frame
    {
#ifdef Q_OS_LINUX
        ~cached_frame();
#endif
    };

    QCache<QString, cached_frame> entries_;
};

#ifdef Q_OS_LINUX
void discard_decoded_pixels(QImage image);
#endif
// 把分配器留存的空闲页还给系统，只适合在空闲时调用。
void release_free_memory();
// 返回不小于所需尺寸的最小 JPEG 解码档位，没有合适档位时返回原尺寸。
QSize reduced_jpeg_size(QSize original, QSizeF required);
std::pair<QImage, QString> load_image_file(const QString& path, qsizetype prefetch_budget = 0, const std::function<bool()>& cancelled = {});
bool fits_decode_budget(QImageReader& reader, QSize size);

#endif
