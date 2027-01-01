#ifndef IMAGE_VIEWER_JPEG_TILES_ITEM_H
#define IMAGE_VIEWER_JPEG_TILES_ITEM_H

#include <atomic>
#include <memory>
#include <QFutureWatcher>
#include <QGraphicsObject>
#include <QHash>
#include <QImage>
#include <QPoint>
#include <QRect>
#include <QSize>
#include <QString>
#include <QTransform>
#include "common_types.h"

class jpeg_region_reader;
struct jpeg_tile_source;

// 在低分辨率底图上方按需显示大幅 JPEG 的可见图块，坐标单位是方向校正后的原图像素。
class jpeg_tiles_item : public QGraphicsObject
{
    Q_OBJECT

   public:
    jpeg_tiles_item(QString path, image_version version, QSize original_size, const jpeg_tile_source& source);
    ~jpeg_tiles_item() override;

    // 两层图块、解码中的图块合计不超过此值。
    static constexpr qsizetype kMaxTileBytes = 96 * 1024 * 1024;

    // 指定当前可见范围和解码档位，缺少的图块在后台补齐。可见范围超出预算时返回 false，不做任何解码。
    [[nodiscard]] bool show_region(const QRectF& visible, int divisor);
    // 停止后台解码并保留已有图块，直到再次指定范围。
    void pause();

    [[nodiscard]] bool is_complete() const;
    [[nodiscard]] qsizetype tile_bytes() const;
    [[nodiscard]] QRectF boundingRect() const override { return {QPointF(), QSizeF(original_size_)}; }
    void paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget* widget) override;

   signals:
    void source_changed();
    void decode_failed();

   private:
    enum class decode_status { done, source_changed, failed };
    struct layer
    {
        int divisor = 0;
        QSize raw_size;
        // 键是未校正方向时的图块行列，图像已校正方向。
        QHash<QPoint, QImage> tiles;
    };
    struct spectral_tiles;
    struct decode_request
    {
        QString path;
        image_version version;
        QTransform correction;
        int divisor;
        QSize raw_size;
        QRect tiles;
        QList<QPoint> present;
        std::shared_ptr<std::atomic<bool>> stopped;
        std::shared_ptr<spectral_tiles> spectral;
    };
    struct decode_result
    {
        decode_status status = decode_status::failed;
        int divisor = 0;
        std::shared_ptr<jpeg_region_reader> reader;
        QHash<QPoint, QImage> tiles;
    };

    static decode_result decode(const decode_request& request, std::shared_ptr<jpeg_region_reader> reader);
    static QRect tile_rect(const layer& source, QPoint tile);
    static qsizetype area_bytes(const layer& source, const QRect& tiles);
    static qsizetype layer_bytes(const layer& source);
    [[nodiscard]] QRect prefetch_tiles(const QRectF& visible) const;
    void switch_layer(int divisor);
    void stop_decoding();
    [[nodiscard]] QSize layer_size(const layer& source) const;
    [[nodiscard]] QTransform to_oriented(const layer& source) const;
    [[nodiscard]] QRect covering_tiles(const layer& source, const QRectF& area) const;
    [[nodiscard]] QRect next_tiles(const QRect& area) const;
    [[nodiscard]] int rows_above(int row) const;
    void paint_layer(QPainter* painter, const layer& source, const QRectF& exposed) const;
    void load_missing();
    void finish_decode();
    // 为即将解码的 reserved 字节让出空间，由远及近淘汰预备范围之外的图块。
    void evict_distant(qsizetype reserved);
    static void discard(QImage tile);
    static void discard(layer& source);

    const QString path_;
    const image_version version_;
    const QSize original_size_;
    const QTransform correction_;
    layer current_;
    // 换档时保留上一档图块，直到新档位铺满可见范围。
    layer previous_;
    QRect visible_tiles_;
    QRect wanted_tiles_;
    QRect decoding_tiles_;
    bool paused_ = true;
    std::shared_ptr<spectral_tiles> spectral_;
    std::shared_ptr<jpeg_region_reader> reader_;
    std::shared_ptr<std::atomic<bool>> stopped_;
    QFutureWatcher<decode_result> watcher_;
};

#endif
