#ifndef PREVIEW_CONTROLLER_H
#define PREVIEW_CONTROLLER_H

#include <QFuture>
#include <memory>
#include "image_decode.h"

class preview_controller
{
   public:
    static constexpr qsizetype kWorkingBytes = (256 - kThumbnailCacheMiB) * 1024 * 1024;
    static constexpr qsizetype kPrefetchBytes = 64 * 1024 * 1024;

    explicit preview_controller(std::shared_ptr<image_pipeline> pipeline);
    static bool uses_movie_pool(const preview_result& request);
    QFuture<preview_result> load(preview_result request, QSize viewport, QSize overview = {}) const;
    QFuture<preview_result> prefetch(QString path, QSize viewport, QSize overview) const;

    const preview_frame* find(const QString& path, QSize viewport);
    void insert(const preview_frame& frame);
    bool has_prefetch(const QString& path) const;
    std::optional<preview_frame> take_prefetch(const preview_result& request);
    void remember_prefetch(const preview_frame& frame, QSize viewport);
    void reserve_detail(qsizetype bytes);
    void release_idle(bool foreground, const QString& previous);
    void clear();

   private:
    static constexpr qsizetype kFullBytes = 64 * 1024 * 1024;
    static constexpr qsizetype kReducedBytes = 32 * 1024 * 1024;
    std::shared_ptr<image_pipeline> pipeline_;
    preview_cache full_{kFullBytes};
    preview_cache reduced_{kReducedBytes};
    std::optional<preview_frame> prefetched_;
};

#endif
