#ifndef IMAGE_VIEWER_JPEG_SCAN_H
#define IMAGE_VIEWER_JPEG_SCAN_H

#include <QList>

class image_file;

// 每八行 MCU 记录一次偏移，此时下一个重启标记恰为 RST0。
constexpr int kRestartCycle = 8;

// 从熵数据起点查找下一段。按行索引还要验证重启顺序、行数和结束标记。
qint64 jpeg_scan_end(image_file& file, qint64 limit, int rows = 0, QList<int>* offsets = nullptr);

#endif
