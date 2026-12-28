#include "file_size_text.h"

QString file_size_text(qint64 bytes)
{
    constexpr qint64 kKiB = 1024;
    constexpr qint64 kMiB = 1024 * kKiB;
    if (bytes < kKiB)
    {
        return QString("%1 B").arg(bytes);
    }
    // 先拆出整单位，再对余数四舍五入，避免大文件的浮点精度损失和乘法溢出。
    const bool mb = bytes >= kMiB;
    const qint64 unit = mb ? kMiB : kKiB;
    const int scale = mb ? 100 : 10;
    const auto value = (bytes / unit) * scale + ((bytes % unit) * scale + unit / 2) / unit;
    return QString("%1.%2 %3").arg(value / scale).arg(value % scale, mb ? 2 : 1, 10, QChar('0')).arg(mb ? "MB" : "KB");
}
