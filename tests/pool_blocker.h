#pragma once

#include <QSemaphore>
#include <QtConcurrent>

// 等待占位任务启动，确保测试提交的布局或解码只能排队。
class pool_blocker
{
   public:
    pool_blocker() : max_threads_(QThreadPool::globalInstance()->maxThreadCount())
    {
        QThreadPool::globalInstance()->setMaxThreadCount(1);
        future_ = QtConcurrent::run([this]()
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
        QThreadPool::globalInstance()->setMaxThreadCount(max_threads_);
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
