#ifndef COMMON_TYPES_H
#define COMMON_TYPES_H

#include <QString>
#include <QSize>
#include <QPixmap>
#include <QList>
#include <QRectF>
#include <QMetaType>

struct image_version
{
    qint64 bytes = -1;
    qint64 seconds = 0;
    qint64 nanos = 0;

    [[nodiscard]] static image_version read(const QString& path);
    bool operator==(const image_version& other) const
    {
        return bytes == other.bytes && seconds == other.seconds && nanos == other.nanos;
    }
};

struct gallery_thumbnail
{
    QPixmap pixmap;
    QSize original_size;
};

struct image_meta
{
    QString path;
    QSize original_size;
};

struct layout_model
{
    QSize original_size;
    QRectF layout_rect;
};

struct load_task
{
    quint64 id;
    QString path;
    QSize target_size;
    int session_id;
    QSize original_size;
    // 源图坐标。为空时请求完整缩略图。
    QRect clip;
};

struct layout_result
{
    std::vector<QRectF> rects;
    std::vector<int> col_heights;
    std::vector<int> item_bottom_index;
    int max_height = 0;
    int view_width = 0;
    int generation = 0;
    size_t input_count = 0;
    bool compact = false;
};

Q_DECLARE_METATYPE(load_task)
Q_DECLARE_METATYPE(QList<load_task>)
Q_DECLARE_METATYPE(layout_result)

const int kColumnMargin = 10;
const int kItemMargin = 10;
const int kMinColWidth = 200;
// 卡片高宽比上限，更长的图片只显示顶部，避免一张极端长图撑满整列。
const int kMaxCardAspect = 100;
const int kMaxImageAllocMB = 256;
const int kQtImageReaderAllocMB = 1024;
inline int jpeg_divisor(int width, int target)
{
    int divisor = 1;
    while (divisor < 8 && width / (divisor * 2) >= target) { divisor *= 2; }
    return divisor;
}

inline bool use_band_reader(QSize size)
{
#ifdef IMAGEVIEWER_JPEG_BANDS
    return qint64{size.width()} * size.height() >= 6 * 1024 * 1024;
#else
    Q_UNUSED(size);
    return false;
#endif
}

inline constexpr int kThumbnailCacheMiB = 64;
inline constexpr int kMaxThumbnailTasks = 64;

#endif
