#include "file_size_text.h"

QString file_size_text(qint64 bytes)
{
    constexpr qint64 kKiB = 1024;
    constexpr qint64 kMiB = 1024 * kKiB;
    if (bytes < kKiB)
    {
        return QString("%1 B").arg(bytes);
    }
    if (bytes < kMiB)
    {
        return QString("%1 KB").arg(static_cast<double>(bytes) / kKiB, 0, 'f', 1);
    }
    return QString("%1 MB").arg(static_cast<double>(bytes) / kMiB, 0, 'f', 2);
}
