#ifndef PNG_THUMBNAIL_H
#define PNG_THUMBNAIL_H

#include <QtGlobal>

class QImage;
class QImageReader;

[[nodiscard]] QImage read_png_thumbnail(QImageReader& reader, qsizetype pixel_budget);

#endif
