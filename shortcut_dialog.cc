#include "shortcut_dialog.h"
#include "app_theme.h"
#include "window_title_bar.h"

#include <algorithm>
#include <QAction>
#include <QApplication>
#include <QDialog>
#include <QDialogButtonBox>
#include <QFile>
#include <QHeaderView>
#include <QLabel>
#include <QIcon>
#include <QPushButton>
#include <QMoveEvent>
#include <QStyle>
#include <QScrollBar>
#include <QShortcut>
#include <QTableWidget>
#include <QTableWidgetItem>
#include <QVBoxLayout>

namespace
{
class shortcut_dialog final : public QDialog
{
   public:
    explicit shortcut_dialog(QWidget* parent) : QDialog(parent)
    {
        parent->installEventFilter(this);
    }

    void place()
    {
        const auto bounds = parent_bounds();
        update_limits(bounds.size());
        setGeometry(QStyle::alignedRect(layoutDirection(), Qt::AlignCenter, sizeHint().boundedTo(bounds.size()), bounds));
    }

    void drag(QRect rect, Qt::Edges edges, QPoint delta)
    {
        if (!edges)
        {
            constrain(rect.topLeft() + delta);
            return;
        }
        // 拖到边界时保持对边不动，避免窗口管理器先放大再把整个弹窗推回去。
        const auto bounds = parent_bounds();
        if (!bounds.contains(rect)) { return; }
        if (edges & Qt::LeftEdge)
        {
            rect.setLeft(std::clamp(rect.left() + delta.x(), bounds.left(), rect.right() - minimumWidth() + 1));
        }
        if (edges & Qt::RightEdge)
        {
            rect.setRight(std::clamp(rect.right() + delta.x(), rect.left() + minimumWidth() - 1, bounds.right()));
        }
        if (edges & Qt::TopEdge)
        {
            rect.setTop(std::clamp(rect.top() + delta.y(), bounds.top(), rect.bottom() - minimumHeight() + 1));
        }
        if (edges & Qt::BottomEdge)
        {
            rect.setBottom(std::clamp(rect.bottom() + delta.y(), rect.top() + minimumHeight() - 1, bounds.bottom()));
        }
        setGeometry(rect);
    }

   protected:
    bool eventFilter(QObject* target, QEvent* event) override
    {
        if (target == parentWidget() && isVisible())
        {
            if (event->type() == QEvent::Resize)
            {
                update_limits(parent_bounds().size());
                constrain(pos());
            }
            if (event->type() == QEvent::Move)
            {
                auto* move = static_cast<QMoveEvent*>(event);
                constrain(pos() + move->pos() - move->oldPos());
            }
        }
        return QDialog::eventFilter(target, event);
    }

    void moveEvent(QMoveEvent* event) override
    {
        QDialog::moveEvent(event);
        constrain(pos());
    }

    void resizeEvent(QResizeEvent* event) override
    {
        QDialog::resizeEvent(event);
        constrain(pos());
    }

   private:
    void update_limits(QSize limit)
    {
        setMinimumSize(QSize(320, 200).boundedTo(limit));
        setMaximumSize(limit);
    }

    QRect parent_bounds() const
    {
        auto* owner = parentWidget();
        const QRect bounds(owner->mapToGlobal(QPoint()), owner->size());
        return bounds.adjusted(12, 12, -12, -12);
    }

    void constrain(QPoint origin)
    {
        const auto bounds = parent_bounds();
        origin.setX(std::clamp(origin.x(), bounds.x(), bounds.x() + std::max(0, bounds.width() - width())));
        origin.setY(std::clamp(origin.y(), bounds.y(), bounds.y() + std::max(0, bounds.height() - height())));
        if (origin != pos()) { move(origin); }
    }
};

class shortcut_table final : public QTableWidget
{
   public:
    shortcut_table(shortcut_window window, QWidget* parent) : QTableWidget(0, 2, parent)
    {
        setObjectName("shortcut_table");
        setAccessibleName("快捷键列表");
        setHorizontalHeaderLabels({"操作", "按键或手势"});
        setEditTriggers(NoEditTriggers);
        setSelectionMode(NoSelection);
        setFocusPolicy(Qt::NoFocus);
        setShowGrid(false);
        setTextElideMode(Qt::ElideNone);
        setVerticalScrollMode(ScrollPerPixel);
        horizontalHeader()->hide();
        horizontalHeader()->setSectionResizeMode(0, QHeaderView::Stretch);
        horizontalHeader()->setSectionResizeMode(1, QHeaderView::Fixed);
        verticalHeader()->hide();
        verticalHeader()->setSectionResizeMode(QHeaderView::Fixed);

        QFile file(":/shortcuts.tsv");
        if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) { return; }
        QString group;
        while (!file.atEnd())
        {
            const auto fields = QString::fromUtf8(file.readLine()).trimmed().split('\t');
            if (fields.size() != 3 || (window == shortcut_window::preview && fields[0] == "图库")) { continue; }
            if (group != fields[0])
            {
                group = fields[0];
                const int row = rowCount();
                insertRow(row);
                auto* title = new QTableWidgetItem(group);
                setItem(row, 0, title);
                setSpan(row, 0, 1, 2);
            }
            const int row = rowCount();
            insertRow(row);
            auto* action = new QTableWidgetItem(fields[1]);
            action->setData(Qt::AccessibleTextRole, group + " " + fields[1]);
            setItem(row, 0, action);
            auto* binding = new QTableWidgetItem;
            binding->setData(Qt::AccessibleTextRole, fields[2]);
            setItem(row, 1, binding);
            auto* cell = new QWidget;
            auto* keys = new QHBoxLayout(cell);
            keys->setContentsMargins(0, 0, 2, 0);
            keys->setSpacing(5);
            keys->addStretch();
            for (const auto& key : fields[2].split(" / "))
            {
                auto* label = new QLabel(key);
                label->setAlignment(Qt::AlignCenter);
                if (group != "鼠标操作")
                {
                    label->setObjectName("keycap");
                }
                label->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
                keys->addWidget(label, 0, Qt::AlignVCenter);
            }
            setCellWidget(row, 1, cell);
            cell->ensurePolished();
        }
        refresh_theme();
    }

    void changeEvent(QEvent* event) override
    {
        QTableWidget::changeEvent(event);
        if (event->type() == QEvent::PaletteChange || event->type() == QEvent::FontChange) { refresh_theme(); }
    }

    void refresh_theme()
    {
        setAlternatingRowColors(current_theme() == app_theme::mac);
        const auto metrics = fontMetrics();
        verticalHeader()->setMinimumSectionSize(std::max(32, metrics.height() + 12));
        auto bold = font();
        bold.setBold(true);
        int key_width = 0;
        for (int row = 0; row < rowCount(); ++row)
        {
            if (columnSpan(row, 0) > 1)
            {
                auto* title = item(row, 0);
                title->setFont(bold);
                title->setBackground(QApplication::palette().alternateBase());
            }
            else if (auto* cell = cellWidget(row, 1))
            {
                for (auto* label : cell->findChildren<QLabel*>("keycap"))
                {
                    label->setMinimumSize(std::max(24, metrics.horizontalAdvance(label->text()) + 16), metrics.height() + 6);
                }
                key_width = std::max(key_width, cell->sizeHint().width());
            }
        }
        // 按全部组合键确定列宽，避免滚动后才出现的长按键被裁切。
        setColumnWidth(1, key_width + 16);  // 两侧各 8 像素的单元格内边距。
        update_row_heights();
    }

    void resizeEvent(QResizeEvent* event) override
    {
        QTableWidget::resizeEvent(event);
        update_row_heights();
    }

    void update_row_heights()
    {
        // 隐藏表头后，Qt 不会随伸缩列的宽度变化重新计算换行行高。
        const int width = std::max(1, columnWidth(0) - 24);
        const auto metrics = fontMetrics();
        for (int row = 0; row < rowCount(); ++row)
        {
            if (columnSpan(row, 0) > 1) { continue; }
            const auto text = item(row, 0)->text();
            const auto bounds = metrics.boundingRect(0, 0, width, 0, Qt::TextWordWrap, text);
            const int lines = metrics.horizontalAdvance(text) > width ? 2 : 1;
            const int text_height = std::max(bounds.height(), lines * metrics.height());
            const int key_height = cellWidget(row, 1)->sizeHint().height() + 8;
            setRowHeight(row, std::max({verticalHeader()->minimumSectionSize(), text_height + 10, key_height}));
        }
    }

    QSize sizeHint() const override
    {
        return {std::max(490, fontMetrics().height() * 26), std::min(620, verticalHeader()->length() + 2 * frameWidth())};
    }
};
}

static void show_shortcuts_dialog(QWidget* parent, shortcut_window window)
{
    shortcut_dialog dialog(parent);
    dialog.setObjectName("shortcut_dialog");
    dialog.setWindowTitle("快捷键");

    auto* layout = setup_dialog_layout(&dialog, [&dialog](QRect rect, Qt::Edges edges, QPoint delta)
    {
        dialog.drag(rect, edges, delta);
    });
    auto* table = new shortcut_table(window, &dialog);
    layout->addWidget(table, 1);

    auto* buttons = new QDialogButtonBox(QDialogButtonBox::Close, &dialog);
    auto* close_button = buttons->button(QDialogButtonBox::Close);
    close_button->setText("关闭");
    close_button->setIcon(QIcon());
    close_button->setDefault(true);
    close_button->setFocus();
    QObject::connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
    layout->addWidget(buttons);

    auto* bar = table->verticalScrollBar();
    const auto bind_scroll = [&dialog, bar](Qt::Key key, QAbstractSlider::SliderAction action)
    {
        new QShortcut(QKeySequence(key), &dialog, [bar, action]() { bar->triggerAction(action); });
    };
    bind_scroll(Qt::Key_Home, QAbstractSlider::SliderToMinimum);
    bind_scroll(Qt::Key_End, QAbstractSlider::SliderToMaximum);
    bind_scroll(Qt::Key_PageUp, QAbstractSlider::SliderPageStepSub);
    bind_scroll(Qt::Key_PageDown, QAbstractSlider::SliderPageStepAdd);
    bind_scroll(Qt::Key_Up, QAbstractSlider::SliderSingleStepSub);
    bind_scroll(Qt::Key_Down, QAbstractSlider::SliderSingleStepAdd);

    dialog.ensurePolished();
    dialog.place();
    dialog.exec();
}

void install_shortcuts(QWidget* parent, shortcut_window window)
{
    auto* action = parent->addAction("快捷键", QKeySequence(Qt::Key_Question), parent, [parent, window]()
    {
        show_shortcuts_dialog(parent, window);
    });
    action->setObjectName("show_shortcuts");
}
