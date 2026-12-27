#ifndef CAPTURE_INFO_H
#define CAPTURE_INFO_H

#include <QString>

class QImageReader;

struct capture_info
{
    QString time;
    QString make;
    QString model;

    void fill_missing(QImageReader& reader);
};

// 读取 JPEG 的 EXIF 拍摄信息；格式不符、缺失或损坏的字段返回空字符串。
capture_info read_capture_info(const QString& path);

#endif
