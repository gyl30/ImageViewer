#ifndef PNG_THUMBNAIL_H
#define PNG_THUMBNAIL_H

#include <QtGlobal>
#include <atomic>

class QImage;
class QImageReader;
class QSize;

[[nodiscard]] qint64 png_stream_bytes(QSize size, QSize target, qint64 file_bytes);

// 两个方向都缩小到一半以下时逐行解码并直接返回缩略图，否则返回原尺寸图像。无法处理时返回空图。
[[nodiscard]] QImage read_png_thumbnail(QImageReader& reader, const QSize& target, bool stream_only, const std::atomic_bool& interrupted);

#endif
