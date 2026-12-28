#include <QEvent>
#include <QFile>
#include <QHBoxLayout>
#include <QIcon>
#include <QIconEngine>
#include <QApplication>
#include <QKeyEvent>
#include <QPainter>
#include <QMainWindow>
#include <QDialog>
#include <QLabel>
#include <QMouseEvent>
#include <QMenu>
#include <QStatusBar>
#include <QRegion>
#include <QToolBar>
#include <QToolButton>
#include <QWindow>
#include "app_theme.h"
#include "window_title_bar.h"

namespace
{
constexpr int kResizeMargin = 5;

QIcon theme_icon(QString path, const QString& directory)
{
    path.replace(":/icons/", directory);
    return QFile::exists(path) ? QIcon(path) : QIcon();
}

class toolbar_icon_engine : public QIconEngine
{
   public:
    explicit toolbar_icon_engine(const QString& path)
        : source_(path), xp_(theme_icon(path, ":/icons/xp/")), mac_(theme_icon(path, ":/icons/mac/")) {}
    QIconEngine* clone() const override { return new toolbar_icon_engine(*this); }
    bool isNull() override { return source_.isNull(); }

    QPixmap pixmap(const QSize& size, QIcon::Mode mode, QIcon::State state) override
    {
        if (size.isEmpty()) { return {}; }
        const auto theme = current_theme();
        const bool xp = theme == app_theme::xp;
        const bool mac = theme == app_theme::mac;
        const QIcon& icon = xp && !xp_.isNull() ? xp_ : mac && !mac_.isNull() ? mac_ : source_;
        // QIconEngine此处已收到目标像素尺寸，不能再应用屏幕倍率。
        QPixmap result = icon.pixmap(size, 1.0, QIcon::Normal, state);
        if (result.isNull()) { return result; }
        const bool enabled = mode == QIcon::Normal || mode == QIcon::Active;
        if (enabled && mac && !mac_.isNull()) { return result; }
        const QPalette palette = QApplication::palette();
        const auto group = mode == QIcon::Disabled ? QPalette::Disabled : QPalette::Active;
        const auto role = mode == QIcon::Selected ? QPalette::HighlightedText : QPalette::ButtonText;
        QColor color = palette.color(group, role);
        if (enabled)
        {
            if (xp) { color = Qt::white; }
            if (mac) { color = QColor("#333333"); }
        }
        QPainter painter(&result);
        painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
        painter.fillRect(result.rect(), color);
        return result;
    }

    void paint(QPainter* painter, const QRect& rect, QIcon::Mode mode, QIcon::State state) override
    {
        const qreal dpr = painter->device()->devicePixelRatioF();
        painter->drawPixmap(rect, pixmap(rect.size() * dpr, mode, state));
    }

   private:
    QIcon source_, xp_, mac_;
};
}

QVBoxLayout* setup_dialog_layout(QDialog* dialog, dialog_drag_handler drag)
{
    auto* frame = new QVBoxLayout(dialog);
    frame->setContentsMargins(0, 0, 0, 0);
    frame->setSpacing(0);
    frame->addWidget(new window_title_bar(dialog, std::move(drag)));
    auto* body = new QWidget(dialog);
    body->setObjectName("dialog_body");
    frame->addWidget(body, 1);
    auto* layout = new QVBoxLayout(body);
    layout->setContentsMargins(12, 8, 12, 8);
    layout->setSpacing(8);
    return layout;
}

QIcon toolbar_icon(const QString& path)
{
    return QIcon(new toolbar_icon_engine(path));
}

window_title_bar::window_title_bar(QMainWindow* owner, QToolBar* toolbar, QMenu* context_menu)
    : QFrame(owner), toolbar_(toolbar)
{
    toolbar->setIconSize(QSize(20, 20));
    toolbar->setToolButtonStyle(Qt::ToolButtonIconOnly);
    for (auto* button : toolbar->findChildren<QToolButton*>()) { button->setIconSize(QSize(20, 20)); }
    toolbar->setContextMenuPolicy(Qt::CustomContextMenu);
    connect(toolbar, &QWidget::customContextMenuRequested, context_menu, [toolbar, context_menu](const QPoint& pos)
    {
        context_menu->popup(toolbar->mapToGlobal(pos));
    });
    owner->addAction("打开右键菜单", QKeySequence("Shift+F10"), context_menu, [owner, context_menu]()
    {
        context_menu->popup(owner->mapToGlobal(owner->rect().center()));
    });

    toolbar->installEventFilter(this);
    owner->statusBar()->setSizeGripEnabled(false);
    owner->statusBar()->setFixedHeight(28);
    setup_frame(owner);
}

window_title_bar::window_title_bar(QDialog* owner, dialog_drag_handler drag)
    : QFrame(owner), dialog_drag_(std::move(drag)), dialog_title_(new QLabel(owner->windowTitle(), this))
{
    dialog_title_->setObjectName("dialog_title");
    dialog_title_->setTextFormat(Qt::PlainText);
    dialog_title_->setAttribute(Qt::WA_TransparentForMouseEvents);
    connect(owner, &QWidget::windowTitleChanged, dialog_title_, &QLabel::setText);
    setup_frame(owner);
}

void window_title_bar::setup_frame(QWidget* owner)
{
    setObjectName("window_title_bar");
    owner->setWindowFlag(Qt::FramelessWindowHint);
    resize_border_ = new QWidget(owner);
    resize_border_->setObjectName("resize_border");
    resize_border_->setMouseTracking(true);
    resize_border_->installEventFilter(this);
    setAutoFillBackground(true);
    bar_layout_ = new QHBoxLayout(this);
    bar_layout_->setSpacing(0);
    if (toolbar_) { bar_layout_->addWidget(toolbar_, 1); }
    else { bar_layout_->addWidget(dialog_title_, 1); }

    auto* controls = new QWidget(this);
    controls->setObjectName("window_controls");
    controls_layout_ = new QHBoxLayout(controls);
    if (toolbar_)
    {
        auto* minimize = new QToolButton(controls);
        minimize->setObjectName("window_minimize");
        minimize->setIcon(toolbar_icon(":/icons/minimize.svg"));
        minimize->setToolTip("最小化");
        minimize->setAccessibleName("最小化");
        controls_layout_->addWidget(minimize);
        connect(minimize, &QToolButton::clicked, owner, &QWidget::showMinimized);

        maximize_button_ = new QToolButton(controls);
        maximize_button_->setObjectName("window_maximize");
        controls_layout_->addWidget(maximize_button_);
        connect(maximize_button_, &QToolButton::clicked, this, &window_title_bar::toggle_maximized);
    }

    close_button_ = new QToolButton(controls);
    close_button_->setObjectName("window_close");
    close_button_->setIcon(toolbar_icon(":/icons/close.svg"));
    close_button_->setToolTip("关闭");
    close_button_->setAccessibleName("关闭");
    controls_layout_->addWidget(close_button_);
    connect(close_button_, &QToolButton::clicked, owner, &QWidget::close);
    bar_layout_->addWidget(controls);

    owner->installEventFilter(this);
    installEventFilter(this);
    for (auto* button : findChildren<QToolButton*>())
    {
        if (button->objectName() != "qt_toolbar_ext_button") { button->setFocusPolicy(Qt::TabFocus); }
    }
    update_palette();
    update_window_controls();
}

void window_title_bar::update_palette()
{
    const auto theme = current_theme();
    const bool xp = theme == app_theme::xp;
    const bool mac = theme == app_theme::mac;
    QWidget* controls = controls_layout_->parentWidget();
    if (mac != (bar_layout_->indexOf(controls) == 0))
    {
        bar_layout_->removeWidget(controls);
        bar_layout_->insertWidget(mac ? 0 : -1, controls);
        controls_layout_->removeWidget(close_button_);
        controls_layout_->insertWidget(mac ? 0 : -1, close_button_);
    }
    bar_layout_->setContentsMargins(mac ? 7 : 5, 0, 6, 0);
    controls_layout_->setContentsMargins(mac ? 0 : 8, 0, mac ? 6 : 0, 0);
    controls_layout_->setSpacing(xp ? 2 : 0);
    const QSize button_size = mac ? QSize(20, 24) : xp ? QSize(26, 24) : QSize(36, 36);
    const int icon_size = mac ? 0 : xp ? 16 : 20;
    for (auto* button : controls->findChildren<QToolButton*>())
    {
        button->setFixedSize(button_size);
        button->setIconSize(QSize(icon_size, icon_size));
    }

    if (dialog_title_)
    {
        dialog_title_->setAlignment(mac ? Qt::AlignCenter : Qt::AlignLeft | Qt::AlignVCenter);
        dialog_title_->setContentsMargins(mac ? 0 : 8, 5, mac ? controls->sizeHint().width() : 0, 5);
    }
    if (xp || mac)
    {
        setStyleSheet({});
        controls->setStyleSheet({});
        return;
    }
    const QPalette palette = QApplication::palette();
    const QString hover = palette.color(QPalette::AlternateBase).name();
    const QString pressed = palette.color(QPalette::Mid).name();
    const QString accent = palette.color(QPalette::Highlight).name();
    setStyleSheet(QString(
        "QToolBar { background: transparent; border: 0; spacing: 1px; padding: 4px 0; }"
        "QToolButton { padding: 6px; min-height: 20px; border: 1px solid transparent; border-radius: 5px; }"
        "QToolButton::menu-indicator, QToolButton::menu-arrow { image: none; }"
        "QToolButton:hover { background: %1; }"
        "QToolButton:checked { background: %1; border-color: %2; }"
        "QToolButton:pressed { background: %3; }"
        "QToolButton:focus { border: 2px solid %2; padding: 5px; }")
        .arg(hover, accent, pressed));
    controls->setStyleSheet(QString(
        "QToolButton { border: 0; border-radius: 5px; padding: 8px; }"
        "QToolButton:hover, QToolButton:focus { background: %1; } QToolButton:pressed { background: %2; }").arg(hover, pressed));
}

void window_title_bar::toggle_maximized()
{
    if (!maximize_button_ || window()->isFullScreen()) { return; }
    if (window()->isMaximized()) { window()->showNormal(); }
    else { window()->showMaximized(); }
}

void window_title_bar::update_window_controls()
{
    if (maximize_button_)
    {
        const bool maximized = window()->isMaximized();
        const bool full_screen = window()->isFullScreen();
        maximize_button_->setIcon(toolbar_icon(maximized ? ":/icons/restore.svg" : ":/icons/maximize.svg"));
        maximize_button_->setToolTip(maximized ? "还原" : "最大化");
        maximize_button_->setAccessibleName(maximize_button_->toolTip());
        maximize_button_->setEnabled(!full_screen);
    }
    update_frame();
}

void window_title_bar::update_frame()
{
    auto* owner = window();
    const bool resizable = !owner->isMaximized() && !owner->isFullScreen();
    const auto theme = current_theme();
    const bool thin_border = dialog_title_ || theme == app_theme::mac;
    const int border = theme == app_theme::xp ? 3 : thin_border ? 1 : 0;
    const int margin = resizable ? border : 0;
    owner->setContentsMargins(margin, margin, margin, margin);
    resize_border_->setVisible(resizable);
    if (resizable)
    {
        const QRect bounds = owner->rect();
        resize_border_->setGeometry(bounds);
        resize_border_->setMask(QRegion(bounds) - bounds.marginsRemoved(QMargins(kResizeMargin, kResizeMargin, kResizeMargin, kResizeMargin)));
        resize_border_->raise();
    }
}

void window_title_bar::keyPressEvent(QKeyEvent* event)
{
    auto* button = qobject_cast<QToolButton*>(focusWidget());
    if (button &&
        (event->key() == Qt::Key_Return || event->key() == Qt::Key_Enter) && (event->modifiers() & ~Qt::KeypadModifier) == Qt::NoModifier)
    {
        if (!event->isAutoRepeat())
        {
            if (button->popupMode() == QToolButton::InstantPopup && button->menu()) { button->showMenu(); }
            else { button->click(); }
        }
        return;
    }
    QFrame::keyPressEvent(event);
}

bool window_title_bar::start_drag(QMouseEvent* mouse, Qt::Edges edges)
{
    if (!dialog_drag_)
    {
        auto* handle = window()->windowHandle();
        return edges ? handle->startSystemResize(edges) : handle->startSystemMove();
    }
    drag_start_ = mouse->globalPosition().toPoint();
    drag_geometry_ = window()->geometry();
    drag_edges_ = edges;
    return true;
}

bool window_title_bar::eventFilter(QObject* watched, QEvent* event)
{
    auto* owner = window();
    if (watched == owner && event->type() == QEvent::PaletteChange)
    {
        update_palette();
        update_frame();
    }
    if (watched == owner && event->type() == QEvent::Resize) { update_frame(); }
    if (watched == owner && event->type() == QEvent::WindowStateChange)
    {
        update_window_controls();
    }
    if ((watched == this || watched == resize_border_) && drag_geometry_.isValid())
    {
        if (event->type() == QEvent::MouseMove)
        {
            auto* mouse = static_cast<QMouseEvent*>(event);
            if (mouse->buttons().testFlag(Qt::LeftButton))
            {
                dialog_drag_(drag_geometry_, drag_edges_, mouse->globalPosition().toPoint() - drag_start_);
                return true;
            }
            drag_geometry_ = {};
        }
        if (event->type() == QEvent::MouseButtonRelease) { drag_geometry_ = {}; }
    }
    if ((watched == this || watched == toolbar_) && event->type() == QEvent::MouseButtonDblClick)
    {
        if (static_cast<QMouseEvent*>(event)->button() == Qt::LeftButton)
        {
            toggle_maximized();
            return true;
        }
    }
    if ((watched == this || watched == toolbar_) && event->type() == QEvent::MouseButtonPress)
    {
        if (static_cast<QMouseEvent*>(event)->button() == Qt::LeftButton)
        {
            start_drag(static_cast<QMouseEvent*>(event));
            return true;
        }
    }
    if (watched == resize_border_ &&
        (event->type() == QEvent::MouseMove || event->type() == QEvent::MouseButtonPress))
    {
        auto* mouse = static_cast<QMouseEvent*>(event);
        const QPointF pos = mouse->position();
        Qt::Edges edges;
        if (pos.x() < kResizeMargin) { edges |= Qt::LeftEdge; }
        if (pos.x() >= owner->width() - kResizeMargin) { edges |= Qt::RightEdge; }
        if (pos.y() < kResizeMargin) { edges |= Qt::TopEdge; }
        if (pos.y() >= owner->height() - kResizeMargin) { edges |= Qt::BottomEdge; }
        if (event->type() == QEvent::MouseMove)
        {
            if (edges == (Qt::LeftEdge | Qt::TopEdge) || edges == (Qt::RightEdge | Qt::BottomEdge))
            {
                resize_border_->setCursor(Qt::SizeFDiagCursor);
            }
            else if (edges == (Qt::RightEdge | Qt::TopEdge) || edges == (Qt::LeftEdge | Qt::BottomEdge))
            {
                resize_border_->setCursor(Qt::SizeBDiagCursor);
            }
            else if (edges.testFlag(Qt::LeftEdge) || edges.testFlag(Qt::RightEdge))
            {
                resize_border_->setCursor(Qt::SizeHorCursor);
            }
            else if (edges.testFlag(Qt::TopEdge) || edges.testFlag(Qt::BottomEdge))
            {
                resize_border_->setCursor(Qt::SizeVerCursor);
            }
            else { resize_border_->unsetCursor(); }
        }
        else if (mouse->button() == Qt::LeftButton && edges != Qt::Edges())
        {
            return start_drag(mouse, edges);
        }
    }
    return QFrame::eventFilter(watched, event);
}
