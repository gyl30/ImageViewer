#ifndef CAPTURE_INFO_H
#define CAPTURE_INFO_H

#include <QString>
#include <QTransform>

class QImageReader;
class QIODevice;

struct capture_info
{
    QString time;
    QString make;
    QString model;
    QTransform orientation;

    void fill_missing(QImageReader& reader);
};

struct image_orientation
{
    bool swaps_axes;
    QTransform correction;
};

image_orientation read_orientation(QImageReader& reader, const QString& path);
bool is_streaming_jpeg(QIODevice& device);
capture_info read_capture_info(const QString& path);

#endif
