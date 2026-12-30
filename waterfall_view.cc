#include <QElapsedTimer>
#include <QScrollBar>
#include <QScreen>
#include <QResizeEvent>
#include <algorithm>
#include "waterfall_view.h"
#include "waterfall_scene.h"

waterfall_view::waterfall_view(QWidget* parent) : QGraphicsView(parent)
{
    // 图片不足一屏时也从工具栏下方开始，避免缩放窗口时首行上下漂移。
    setAlignment(Qt::AlignTop | Qt::AlignHCenter);
    setViewportUpdateMode(QGraphicsView::SmartViewportUpdate);
    setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    // 按需显示会改变视口宽度并触发重排，内容高度接近视口时将反复切换。
    setVerticalScrollBarPolicy(Qt::ScrollBarAlwaysOn);
    // 内容不足一屏时停用滚动条，样式表据此隐藏滑块。
    auto* bar = verticalScrollBar();
    bar->setEnabled(false);
    connect(bar, &QScrollBar::rangeChanged, bar, [bar](int minimum, int maximum) { bar->setEnabled(maximum > minimum); });
    setDragMode(QGraphicsView::ScrollHandDrag);
    setResizeAnchor(QGraphicsView::AnchorViewCenter);

    debounce_timer_ = new QTimer(this);
    debounce_timer_->setSingleShot(true);
    debounce_timer_->setInterval(150);

    connect(debounce_timer_, &QTimer::timeout, this, &waterfall_view::on_interaction_finished);
    viewport_timer_ = new QTimer(this);
    viewport_timer_->setSingleShot(true);
    connect(viewport_timer_, &QTimer::timeout, this, &waterfall_view::check_visible_area);
}

bool waterfall_view::event(QEvent* event)
{
    const bool result = QGraphicsView::event(event);
    if (event->type() == QEvent::ScreenChangeInternal
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
        || event->type() == QEvent::DevicePixelRatioChange
#endif
    )
    {
        schedule_viewport_update();
    }
    return result;
}

void waterfall_view::paintEvent(QPaintEvent* event)
{
    QElapsedTimer timer;
    timer.start();
    QGraphicsView::paintEvent(event);
    emit painted(timer.nsecsElapsed());
}

void waterfall_view::resizeEvent(QResizeEvent* event)
{
    QGraphicsView::resizeEvent(event);

    debounce_timer_->start();
    schedule_viewport_update();
}

void waterfall_view::scrollContentsBy(int dx, int dy)
{
    QGraphicsView::scrollContentsBy(dx, dy);
    schedule_viewport_update();
}

void waterfall_view::schedule_viewport_update()
{
    if (!viewport_timer_->isActive())
    {
        viewport_timer_->start(static_cast<int>(next_viewport_update_.remainingTime()));
    }
}

void waterfall_view::on_interaction_finished()
{
    const int current_width = viewport()->width();
    // 不与上次通知的宽度比较：期间场景可能已按其他宽度布局。宽度未变时布局本身不做多余工作。
    if (current_width > 0)
    {
        emit view_resized(current_width);
    }
}
void waterfall_view::check_visible_area()
{
    auto* wf_scene = qobject_cast<waterfall_scene*>(scene());
    if (wf_scene == nullptr)
    {
        return;
    }
    const auto* display = screen();
    const qreal rate = display ? display->refreshRate() : 0;
    const int interval = rate > 60 ? std::clamp(qRound(1000 / rate), 4, 16) : 16;
    next_viewport_update_.setRemainingTime(interval);
    const QRect view_rect = viewport()->rect();
    QRectF scene_rect = mapToScene(view_rect).boundingRect();
    wf_scene->update_viewport(scene_rect);
}
