#ifndef IMAGE_DECODE_H
#define IMAGE_DECODE_H

#include <QCache>
#include <QFileInfo>
#include <QImage>
#include <QPixmap>
#include <QString>
#include <functional>
#include <utility>
#include "common_types.h"

class QImageReader;

struct preview_result
{
    explicit preview_result(const QString& path) : source(path), version(image_version::read(path)) {}
    void decode(QSize viewport, qsizetype budget, const std::function<bool()>& cancelled);
    [[nodiscard]] bool is_current() const;

    QFileInfo source;
    image_version version;
    QImage image;
    QSize original_size;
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
bool is_animated_image(const QString& path);
std::pair<QImage, QString> load_image_file(const QString& path, qsizetype prefetch_budget = 0, const std::function<bool()>& cancelled = {});
bool fits_decode_budget(QImageReader& reader, QSize size);

#endif
