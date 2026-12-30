#ifndef PNG_THUMBNAIL_H
#define PNG_THUMBNAIL_H

#include <QtGlobal>
#include <atomic>

class QImage;
class QImageReader;
class QSize;

// 两个方向都缩小到一半以下时逐行解码并直接返回缩略图，否则返回原尺寸图像。无法处理时返回空图。
[[nodiscard]] QImage read_png_thumbnail(QImageReader& reader, const QSize& target, qsizetype pixel_budget, const std::atomic_bool& interrupted);

#endif
