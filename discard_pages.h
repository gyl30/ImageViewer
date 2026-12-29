#ifndef IMAGE_VIEWER_DISCARD_PAGES_H
#define IMAGE_VIEWER_DISCARD_PAGES_H

#include <memory>
#include <sys/mman.h>
#include <unistd.h>

// 工作线程的堆可能保留大块缓冲区。只归还独占范围内的完整页，避免影响相邻分配。
inline void discard_pages(void* data, size_t bytes)
{
    static const long page_size = sysconf(_SC_PAGESIZE);
    if (page_size > 0 && data && std::align(page_size, page_size, data, bytes))
    {
        madvise(data, bytes - bytes % page_size, MADV_DONTNEED);
    }
}

#endif
