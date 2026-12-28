#include "image_viewer_window.h"
#include "shortcut_dialog.h"
#include "window_title_bar.h"

#include <QActionGroup>
#include <QApplication>
#include <QClipboard>
#include <QHBoxLayout>
#include <QInputDialog>
#include <QLabel>
#include <QMap>
#include <QMenu>
#include <QStatusBar>
#include <QTimer>
#include <QToolBar>
#include <QToolButton>

namespace
{
enum class priority { playback, zoom, fullscreen, modes, rotation, interval, files };

// 组内的按钮一起收起，快捷键仍归预览窗口所有。
class preview_toolbar final : public QToolBar
{
   public:
    explicit preview_toolbar(QWidget* parent) : QToolBar("预览", parent)
    {
        setObjectName("preview_toolbar");
        setMovable(false);
        setFloatable(false);
    }

    void finish_navigation()
    {
        for (auto* action : actions())
        {
            auto* widget = widgetForAction(action);
            widget->setAccessibleName(action->text());
            navigation_.append(widget);
        }
    }

    void add_group(const QList<QAction*>& commands, priority rank)
    {
        auto* group = new QWidget(this);
        auto* row = new QHBoxLayout(group);
        row->setContentsMargins(rank == priority::interval ? 2 : 10, 0, 0, 0);
        row->setSpacing(2);
        for (auto* action : commands)
        {
            auto* button = new QToolButton(group);
            button->setObjectName(action->objectName());
            button->setAccessibleName(action->text());
            if (auto* menu = action->menu())
            {
                button->setMenu(menu);
                button->setPopupMode(QToolButton::InstantPopup);
                button->setToolTip(action->toolTip());
                const auto update_label = [button, action]() { button->setText(action->iconText()); };
                connect(action, &QAction::changed, button, update_label);
                update_label();
            }
            else { button->setDefaultAction(action); }
            if (action->icon().isNull()) { button->setToolButtonStyle(Qt::ToolButtonTextOnly); }
            row->addWidget(button);
        }
        auto* slot = addWidget(group);
        groups_.insert(rank, {group, slot});
    }

   protected:
    bool event(QEvent* event) override
    {
        if (event->type() == QEvent::Resize || event->type() == QEvent::LayoutRequest)
        {
            int available = width() - 12;
            for (auto* widget : navigation_) { available -= widget->sizeHint().width() + 2; }
            for (auto it = groups_.cbegin(); it != groups_.cend(); ++it)
            {
                const int cost = it->widget->sizeHint().width() + 2;
                const bool fits = available >= cost || it.key() == priority::playback;
                it->slot->setVisible(fits);
                if (fits) { available -= cost; }
            }
        }
        return QToolBar::event(event);
    }

   private:
    struct button_group
    {
        QWidget* widget;
        QAction* slot;
    };
    QList<QWidget*> navigation_;
    QMap<priority, button_group> groups_;
};
}

void image_viewer_window::set_slideshow_interval(int milliseconds)
{
    slideshow_timer_->setInterval(milliseconds);
    const auto duration = QString("%1 秒").arg(milliseconds / 1000.0);
    interval_menu_->menuAction()->setIconText(duration);
}

void image_viewer_window::setup_toolbar()
{
    auto* toolbar = new preview_toolbar(this);
    auto* back = toolbar->addAction(toolbar_icon(":/icons/grid.svg"), "图库", this, &QWidget::close);
    back->setToolTip("返回图库（Esc）");
    prev_action_ = toolbar->addAction(toolbar_icon(":/icons/previous.svg"), "上一张", this, &image_viewer_window::load_prev_image);
    position_label_ = new QLabel(this);
    position_label_->setObjectName("preview_position");
    position_label_->setMargin(4);
    position_label_->setAlignment(Qt::AlignCenter);
    toolbar->addWidget(position_label_);
    next_action_ = toolbar->addAction(toolbar_icon(":/icons/next.svg"), "下一张", this, &image_viewer_window::load_next_image);
    prev_action_->setToolTip("上一张（H / ← / Backspace）");
    next_action_->setToolTip("下一张（L / → / 空格）");
    toolbar->finish_navigation();

    view_mode_group_ = new QActionGroup(this);
    const auto add_mode = [this](view_mode mode, const QString& label, const QString& icon, const QString& shortcut)
    {
        auto* action = addAction(icon.isEmpty() ? QIcon() : toolbar_icon(icon), label, QKeySequence(shortcut),
                                 this, [this, mode]() { set_view_mode(mode); });
        action->setCheckable(true);
        action->setToolTip(QString("%1（%2）").arg(label, shortcut));
        action->setData(static_cast<int>(mode));
        view_mode_group_->addAction(action);
    };
    add_mode(view_mode::fit_window, "适应窗口", ":/icons/fit.svg", "Ctrl+0");
    add_mode(view_mode::actual_size, "1:1", {}, "Ctrl+1");
    add_mode(view_mode::fit_width, "适应宽度", ":/icons/fit-width.svg", "Ctrl+2");
    auto* smaller = addAction(toolbar_icon(":/icons/zoom-out.svg"), "缩小", QKeySequence::ZoomOut, this, &image_viewer_window::zoom_out);
    auto* larger = addAction(toolbar_icon(":/icons/zoom-in.svg"), "放大", QKeySequence::ZoomIn, this, &image_viewer_window::zoom_in);
    smaller->setToolTip("缩小（-）");
    larger->setToolTip("放大（+）");
    auto* left = addAction(toolbar_icon(":/icons/rotate-left.svg"), "左转", QKeySequence("Ctrl+L"), this, &image_viewer_window::rotate_left);
    auto* right = addAction(toolbar_icon(":/icons/rotate-right.svg"), "右转", QKeySequence("Ctrl+R"), this, &image_viewer_window::rotate_right);
    left->setToolTip("左转（Ctrl+L）");
    right->setToolTip("右转（Ctrl+R）");
    full_screen_action_ = addAction("全屏", QKeySequence(Qt::Key_F11), this, &image_viewer_window::toggle_full_screen);
    full_screen_action_->setCheckable(true);
    const auto update_full_screen = [this](bool active)
    {
        full_screen_action_->setIcon(toolbar_icon(active ? ":/icons/exit-fullscreen.svg" : ":/icons/fullscreen.svg"));
        full_screen_action_->setToolTip(active ? "退出全屏（F11）" : "全屏（F11）");
    };
    connect(full_screen_action_, &QAction::toggled, this, update_full_screen);
    update_full_screen(isFullScreen());
    update_view_mode_actions();

    slideshow_action_ = addAction(toolbar_icon(":/icons/play.svg"), "幻灯片", QKeySequence(Qt::Key_F5));
    slideshow_action_->setObjectName("preview_play");
    slideshow_action_->setCheckable(true);
    slideshow_action_->setToolTip("播放幻灯片（F5）");
    connect(slideshow_action_, &QAction::toggled, this, [this](bool playing)
    {
        slideshow_action_->setIcon(toolbar_icon(playing ? ":/icons/pause.svg" : ":/icons/play.svg"));
        slideshow_action_->setToolTip(playing ? "暂停幻灯片（F5）" : "播放幻灯片（F5）");
        update_slideshow_timer();
    });

    interval_menu_ = new QMenu("播放设置", this);
    interval_menu_->setObjectName("slideshow_interval");
    interval_menu_->menuAction()->setToolTip("设置幻灯片间隔和循环播放");
    track_preview_menu(interval_menu_);
    for (int seconds : {1, 2, 3, 5, 10, 15, 30, 60})
    {
        auto* item = interval_menu_->addAction(QString("%1 秒").arg(seconds), this, [this, seconds]()
        {
            set_slideshow_interval(seconds * 1000);
        });
        item->setCheckable(true);
        connect(interval_menu_, &QMenu::aboutToShow, item, [this, item, seconds]()
        {
            item->setChecked(slideshow_timer_->interval() == seconds * 1000);
        });
    }
    interval_menu_->addAction("自定义…", this, [this]()
    {
        bool ok = false;
        const double seconds = QInputDialog::getDouble(this, "播放间隔", "每张图片显示的秒数", slideshow_timer_->interval() / 1000.0,
                                                       kMinSlideshowIntervalMs / 1000.0, kMaxSlideshowIntervalMs / 1000.0, 3, &ok);
        if (ok) { set_slideshow_interval(qRound(seconds * 1000)); }
    });
    interval_menu_->addSeparator();
    slideshow_loop_action_ = interval_menu_->addAction("循环播放");
    slideshow_loop_action_->setCheckable(true);

    copy_path_action_ = addAction(toolbar_icon(":/icons/copy-path.svg"), "复制路径", QKeySequence("Ctrl+C"), this, [this]()
    {
        QGuiApplication::clipboard()->setText(current_path_);
        statusBar()->showMessage("已复制图片路径", 2000);
    });
    copy_path_action_->setToolTip("复制图片路径（Ctrl+C）");
    reveal_action_ = addAction(toolbar_icon(":/icons/folder.svg"), "定位文件", this, [this]() { emit request_reveal_path(current_path_); });
    reveal_action_->setToolTip("在文件管理器中显示");
    trash_action_ = addAction("移到回收站", QKeySequence(Qt::Key_Delete), this, [this]() { emit request_move_to_trash(current_path_); });
    auto* shortcuts = addAction("快捷键", QKeySequence(Qt::Key_F1), this, [this]()
    {
        show_shortcuts_dialog(this, preview_shortcuts() + common_shortcuts());
    });
    shortcuts->setObjectName("show_shortcuts");
    auto* horizontal = addAction("水平翻转", QKeySequence("Ctrl+H"), this, &image_viewer_window::flip_horizontal);
    auto* vertical = addAction("垂直翻转", QKeySequence("Ctrl+Shift+H"), this, &image_viewer_window::flip_vertical);
    auto* themes = create_theme_menu(this, [this](app_theme theme) { emit request_theme(theme); });

    toolbar->add_group({smaller, larger}, priority::zoom);
    toolbar->add_group(view_mode_group_->actions(), priority::modes);
    toolbar->add_group({left, right}, priority::rotation);
    toolbar->add_group({slideshow_action_}, priority::playback);
    toolbar->add_group({interval_menu_->menuAction()}, priority::interval);
    toolbar->add_group({full_screen_action_}, priority::fullscreen);
    auto* spacer = new QWidget(toolbar);
    spacer->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    spacer->setAttribute(Qt::WA_TransparentForMouseEvents);
    toolbar->addWidget(spacer);
    toolbar->add_group({copy_path_action_, reveal_action_}, priority::files);

    context_menu_ = new QMenu(this);
    context_menu_->setObjectName("preview_context");
    track_preview_menu(context_menu_);
    context_menu_->addAction(full_screen_action_);
    auto* zoom = context_menu_->addMenu("缩放");
    zoom->addActions({smaller, larger});
    zoom->addSeparator();
    zoom->addActions(view_mode_group_->actions());
    auto* orientation = context_menu_->addMenu("旋转与翻转");
    orientation->addActions({left, right});
    orientation->addSeparator();
    orientation->addActions({horizontal, vertical});
    context_menu_->addSeparator();
    context_menu_->addAction(slideshow_action_);
    context_menu_->addMenu(interval_menu_);
    context_menu_->addSeparator();
    context_menu_->addActions({copy_path_action_, reveal_action_});
    context_menu_->addSeparator();
    context_menu_->addMenu(themes);
    context_menu_->addAction(shortcuts);
    context_menu_->addSeparator();
    context_menu_->addAction(trash_action_);
    for (auto* menu : {context_menu_, zoom, orientation}) { simplify_menu_labels(*menu); }
    setMenuWidget(new window_title_bar(this, toolbar, context_menu_));
}
