#ifndef IMAGE_DECODE_H
#define IMAGE_DECODE_H

#include <QCache>
#include <QFileInfo>
#include <QImage>
#include <QString>
#include <functional>
#include <utility>
#include "common_types.h"

class QImageReader;

struct preview_result
{
    explicit preview_result(const QString& path) : source(path), version(image_version::read(path)) {}
    [[nodiscard]] bool is_current() const;

    QFileInfo source;
    image_version version;
    QImage image;
    QString status;
    QString error;
};

class preview_cache
{
   public:
    explicit preview_cache(qsizetype bytes) : entries_(bytes) {}
    [[nodiscard]] const preview_result* find(const QString& path);
    [[nodiscard]] bool contains(const QString& path) const { return entries_.contains(path); }
    void insert(const preview_result& result);
    void clear() { entries_.clear(); }

   private:
    QCache<QString, preview_result> entries_;
};

bool is_animated_image(const QString& path);
std::pair<QImage, QString> load_image_file(const QString& path, qsizetype prefetch_budget = 0, const std::function<bool()>& cancelled = {});
bool fits_decode_budget(QImageReader& reader, QSize size);

#endif
