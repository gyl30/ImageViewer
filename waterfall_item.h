#ifndef WATERFALL_ITEM_H
#define WATERFALL_ITEM_H

#include <QSize>
#include <QElapsedTimer>
#include <QGraphicsPixmapItem>
#include <QGraphicsSceneHoverEvent>
#include "common_types.h"

class waterfall_item : public QGraphicsPixmapItem
{
   public:
    enum class load_state { empty, loading, ready, refreshing, failed };
    explicit waterfall_item(QGraphicsItem* parent = nullptr);

    void bind_model(const layout_model& model, int index, const QString& path, int display_width, quint64 request_id);
    void reset();
    [[nodiscard]] QRect start_request(quint64 id, int width, QRect region);
    void record_decode_time() { if (request_time_.isValid()) { decode_ms_ = request_time_.elapsed(); } }
    [[nodiscard]] qint64 decode_ms() const { return decode_ms_; }
    bool cancel_outside(const QRect& visible);
    [[nodiscard]] int requested_width() const { return requested_width_; }

    [[nodiscard]] int get_index() const { return index_; }
    [[nodiscard]] QString get_path() const { return path_; }
    [[nodiscard]] QSize get_original_size() const { return original_size_; }
    [[nodiscard]] quint64 get_request_id() const { return current_request_id_; }
    [[nodiscard]] load_state state() const { return state_; }
    void set_preview(QRect clip, const QPixmap& pixmap);
    [[nodiscard]] QRect preview_region() const { return preview_.rows; }
    void set_pixmap_safe(const QPixmap& pixmap, image_version version = {}, QRect clip = {});
    [[nodiscard]] qint64 displayed_bytes() const;
    [[nodiscard]] QRect displayed_region() const { return clip_; }
    [[nodiscard]] QPainterPath shape() const override;
    [[nodiscard]] gallery_thumbnail thumbnail(image_version version) const;
    [[nodiscard]] QRectF boundingRect() const override;

   protected:
    void hoverEnterEvent(QGraphicsSceneHoverEvent* event) override;
    void hoverLeaveEvent(QGraphicsSceneHoverEvent* event) override;
    void paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget* widget) override;

   private:
    void update_scale();

   private:
    int index_ = -1;
    QString path_;
    QSize original_size_;
    image_version version_;
    struct band
    {
        QRect rows;
        QPixmap pixels;
    };
    QList<band> bands_;
    band preview_;
    QRect clip_;
    QRect requested_region_;
    QElapsedTimer request_time_;
    qint64 decode_ms_ = 0;
    int target_width_ = 0;
    int target_height_ = 0;
    quint64 current_request_id_ = 0;
    int requested_width_ = 0;
    bool is_hovered_ = false;
    load_state state_ = load_state::empty;
};

#endif
