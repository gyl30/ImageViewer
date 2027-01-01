#pragma once

#include <QSemaphore>
#include <QtConcurrent>
#include "image_workers.h"

// 等待占位任务启动，确保测试提交的布局或解码只能排队。
class pool_blocker
{
   public:
    pool_blocker() : max_threads_(image_workers()->maxThreadCount())
    {
        image_workers()->setMaxThreadCount(1);
        future_ = QtConcurrent::run(image_workers(), [this]()
        {
            started_.release();
            gate_.acquire();
        });
        started_.acquire();
    }

    ~pool_blocker()
    {
        unblock();
        future_.waitForFinished();
        image_workers()->setMaxThreadCount(max_threads_);
    }

    void unblock()
    {
        if (!released_)
        {
            released_ = true;
            gate_.release();
        }
    }

   private:
    int max_threads_;
    bool released_ = false;
    QSemaphore started_;
    QSemaphore gate_;
    QFuture<void> future_;
};
