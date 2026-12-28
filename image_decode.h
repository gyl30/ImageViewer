#ifndef IMAGE_DECODE_H
#define IMAGE_DECODE_H

#include <QImage>
#include <QString>
#include <utility>

class QImageReader;

bool is_animated_image(const QString& path);
std::pair<QImage, QString> load_image_file(const QString& path);
bool fits_decode_budget(QImageReader& reader, QSize size);

#endif
