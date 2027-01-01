#ifndef IMAGE_WORKERS_H
#define IMAGE_WORKERS_H

#include <QThreadPool>

// Qt 6.4 的栅格绘制会同步等待全局线程池，图片任务不能占住它。
inline QThreadPool* image_workers()
{
    static QThreadPool pool;
    return &pool;
}

#endif
