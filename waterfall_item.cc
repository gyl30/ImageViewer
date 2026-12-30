#include <QPen>
#include <QBrush>
#include <QPainter>
#include <QApplication>
#include <QPainterPath>
#include <QPalette>
#include <algorithm>
#include "tooltip_text.h"
#include "waterfall_item.h"

static QPixmap& get_placeholder()
{
    static QPixmap p(1, 1);
    if (p.width() == 1)
    {
        p = QPixmap(200, 200);
        p.fill(Qt::lightGray);
    }
    return p;
}

waterfall_item::waterfall_item(QGraphicsItem* parent) : QGraphicsPixmapItem(parent)
{
    setFlag(QGraphicsItem::ItemIsSelectable);
    setFlag(QGraphicsItem::ItemIsFocusable);
    setShapeMode(QGraphicsPixmapItem::BoundingRectShape);
    setAcceptHoverEvents(true);
    setPixmap(get_placeholder());
    setTransformationMode(Qt::SmoothTransformation);
    setCursor(Qt::PointingHandCursor);
}

void waterfall_item::bind_model(const layout_model& model, int index, const QString& path, int display_width, quint64 request_id)
{
    prepareGeometryChange();
    target_height_ = qRound(model.layout_rect.height());
    if (current_request_id_ != request_id || path_ != path)
    {
        setPixmap(get_placeholder());
        clip_ = {};
        state_ = request_id == 0 ? load_state::empty : load_state::loading;
    }

    index_ = index;
    path_ = path;
    original_size_ = model.original_size;
    target_width_ = display_width;
    current_request_id_ = request_id;

    is_hovered_ = false;
    setZValue(0);

    setPos(model.layout_rect.topLeft());
    setToolTip(literal_tooltip(path));
    update_scale();
    setVisible(true);
}

bool waterfall_item::cancel_outside(const QRect& visible)
{
    if (requested_region_.isEmpty() || visible.isEmpty() || requested_region_.intersects(visible)) { return false; }
    current_request_id_ = 0;
    requested_region_ = {};
    state_ = state_ == load_state::refreshing ? load_state::ready : load_state::empty;
    return true;
}

void waterfall_item::start_request(quint64 id, int width, QRect region)
{
    requested_region_ = region;
    current_request_id_ = id;
    requested_width_ = width;
    state_ = state_ == load_state::ready ? load_state::refreshing : load_state::loading;
}

void waterfall_item::reset()
{
    index_ = -1;
    path_.clear();
    original_size_ = QSize();
    current_request_id_ = 0;
    requested_width_ = 0;
    requested_region_ = {};
    clip_ = {};
    is_hovered_ = false;

    setPixmap(get_placeholder());
    state_ = load_state::empty;
    setZValue(0);
    setVisible(false);
}

gallery_thumbnail waterfall_item::thumbnail(image_version version) const
{
    if ((state_ != load_state::ready && state_ != load_state::refreshing) ||
        !clip_.isEmpty() || version.bytes < 0 || !(version_ == version) || original_size_.isEmpty())
    {
        return {};
    }
    return {pixmap(), original_size_};
}

void waterfall_item::set_pixmap_safe(const QPixmap& pixmap, image_version version, QRect clip)
{
    requested_region_ = {};
    state_ = pixmap.isNull() && (state_ != load_state::refreshing || !clip_.isEmpty()) ? load_state::failed : load_state::ready;
    if (pixmap.isNull())
    {
        update();
        return;
    }
    version_ = version;
    clip_ = clip;
    if (this->pixmap().cacheKey() == pixmap.cacheKey())
    {
        return;
    }
    setPixmap(pixmap);
    update_scale();
}

void waterfall_item::update_scale()
{
    if (pixmap().isNull() || pixmap().width() == 0 || target_width_ <= 0)
    {
        return;
    }

    const qreal base_scale = static_cast<qreal>(target_width_) / pixmap().width();
    setTransform(QTransform::fromScale(base_scale, base_scale));
    setTransformOriginPoint(QRectF(pixmap().rect()).center());

    setScale(1.0);
}

void waterfall_item::hoverEnterEvent(QGraphicsSceneHoverEvent* event)
{
    setZValue(1.0);

    is_hovered_ = true;

    update();

    QGraphicsPixmapItem::hoverEnterEvent(event);
}

void waterfall_item::hoverLeaveEvent(QGraphicsSceneHoverEvent* event)
{
    setZValue(0.0);

    is_hovered_ = false;

    update();

    QGraphicsPixmapItem::hoverLeaveEvent(event);
}

void waterfall_item::paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget* widget)
{
    Q_UNUSED(option)
    Q_UNUSED(widget)
    const QRectF bounds = boundingRect();
    const qreal scale = transform().m11();
    const qreal radius = std::min({6.0 / scale, bounds.width() / 2, bounds.height() / 2});
    const QPalette palette = QApplication::palette();
    QPainterPath clip;
    clip.addRoundedRect(bounds, radius, radius);
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setRenderHint(QPainter::SmoothPixmapTransform, transformationMode() == Qt::SmoothTransformation);
    painter->setClipPath(clip);
    const bool loaded = state_ == load_state::ready || state_ == load_state::refreshing;
    if (loaded && !clip_.isEmpty())
    {
        painter->fillRect(bounds, palette.alternateBase());
        const qreal ratio = bounds.width() / original_size_.width();
        painter->drawPixmap(QRectF(0, clip_.y() * ratio, bounds.width(), clip_.height() * ratio), pixmap(), pixmap().rect());
    }
    else if (loaded)
    {
        QRectF source(pixmap().rect());
        if (original_size_.height() > qint64{original_size_.width()} * kMaxCardAspect ||
            qint64{original_size_.height()} * target_width_ >= qint64{target_height_ + 1} * original_size_.width())
        {
            // 卡片高度受限时只取顶部，保持图片比例。
            source.setHeight(std::min(source.height(), bounds.height()));
        }
        painter->drawPixmap(bounds, pixmap(), source);
    }
    else
    {
        painter->fillRect(bounds, palette.alternateBase());
        if (bounds.width() * scale >= 80 && bounds.height() * scale >= 32)
        {
            QFont font = painter->font();
            font.setPixelSize(std::max(1, qRound(12 / scale)));
            painter->setFont(font);
            painter->setPen(palette.color(QPalette::Text));
            painter->drawText(bounds, Qt::AlignCenter, state_ == load_state::failed ? "无法读取" : "正在加载…");
        }
    }
    painter->restore();
    if (bounds.height() * scale < 3)
    {
        return;
    }
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    const bool selected = isSelected();
    const qreal unit = 1.0 / scale;
    const qreal border_width = (selected ? 2.0 : 1.0) * unit;
    // 线宽向内收半个，外沿与图片边缘对齐，不露出边框外的像素。
    const qreal inset = border_width / 2;
    const QColor border = selected ? palette.color(QPalette::Highlight) :
        (is_hovered_ ? palette.color(QPalette::Text) : palette.color(QPalette::Mid));
    QPen pen(border, border_width);
    painter->setPen(pen);
    painter->setBrush(Qt::NoBrush);
    painter->drawRoundedRect(bounds.adjusted(inset, inset, -inset, -inset), radius, radius);
    if (hasFocus())
    {
        painter->setPen(QPen(palette.color(QPalette::Text), unit, Qt::DashLine));
        painter->drawRoundedRect(bounds.adjusted(4 * unit, 4 * unit, -4 * unit, -4 * unit), radius, radius);
    }
    painter->restore();
}

QPainterPath waterfall_item::shape() const
{
    QPainterPath path;
    path.addRect(boundingRect());
    return path;
}

QRectF waterfall_item::boundingRect() const
{
    if (target_width_ <= 0 || target_height_ <= 0)
    {
        return QGraphicsPixmapItem::boundingRect();
    }
    const qreal width = pixmap().width();
    return QRectF(0, 0, width, target_height_ * width / target_width_);
}
