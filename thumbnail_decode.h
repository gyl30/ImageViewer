#ifndef THUMBNAIL_DECODE_H
#define THUMBNAIL_DECODE_H

#include <QElapsedTimer>
#include "image_pipeline.h"

inline constexpr qint64 kExclusiveDecodeBytes = 64 * 1024 * 1024;

enum class thumbnail_pass { normal, stream_png, retry_qt };

struct thumbnail_timing
{
    qint64 read_ns = 0;
    QElapsedTimer after_read;
};

bool supports_band(const load_task& task, const image_header& header);
qint64 estimate_stream_bytes(const load_task& task, const image_header& header);
qint64 estimate_decode_bytes(const load_task& task, const image_header& header);
QImage decode_thumbnail(image_pipeline& pipeline, QImageReader& reader, image_file& file, const load_task& task,
                        image_version version, thumbnail_pass pass, const std::atomic_bool& interrupted, thumbnail_timing& timing);

#endif
