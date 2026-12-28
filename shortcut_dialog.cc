#include "shortcut_dialog.h"
#include "app_theme.h"
#include "window_title_bar.h"

#include <algorithm>
#include <QAction>
#include <QDialog>
#include <QDialogButtonBox>
#include <QHeaderView>
#include <QIcon>
#include <QPushButton>
#include <QScreen>
#include <QScrollBar>
#include <QShortcut>
#include <QTableWidget>
#include <QTableWidgetItem>
#include <QVBoxLayout>

QList<shortcut_entry> preview_shortcuts()
{
    return {{"预览", "上一张 / 下一张", "H / L、← / → 或 Backspace / Space"},
            {"预览", "返回图库", "Q / Esc"},
            {"预览", "放大 / 缩小", "+ / - 或 Ctrl+滚轮"},
            {"预览", "原始大小 / 适应窗口", "双击"},
            {"预览", "适应窗口 / 1:1 / 适应宽度", "Ctrl+0 / 1 / 2"},
            {"预览", "首张 / 末张", "Home / End"},
            {"预览", "后退 / 前进翻图", "鼠标侧键，图片完整显示时可用滚轮"},
            {"预览", "左转 / 右转", "Ctrl+L / Ctrl+R"},
            {"预览", "水平 / 垂直翻转", "Ctrl+H / Ctrl+Shift+H"},
            {"预览", "幻灯片", "F5"},
            {"预览", "全屏", "F11 / F"},
            {"预览", "全屏时显示工具栏", "指针移到屏幕顶端"},
            {"预览", "移到回收站", "Delete"}};
}

static QList<shortcut_entry> common_shortcuts()
{
    return {{"通用", "复制图片路径", "Ctrl+C"}, {"通用", "打开右键菜单", "Shift+F10"}, {"通用", "显示快捷键", "?"}};
}

namespace
{
class shortcut_table final : public QTableWidget
{
   public:
    shortcut_table(const QList<shortcut_entry>& entries, QWidget* parent)
        : QTableWidget(static_cast<int>(entries.size()), 3, parent)
    {
        setObjectName("shortcut_table");
        setAccessibleName("快捷键列表");
        setHorizontalHeaderLabels({"范围", "操作", "快捷键"});
        setEditTriggers(NoEditTriggers);
        setSelectionMode(NoSelection);
        setFocusPolicy(Qt::NoFocus);
        setShowGrid(false);
        setAlternatingRowColors(current_theme() == app_theme::mac);
        setVerticalScrollMode(ScrollPerPixel);
        horizontalHeader()->setSectionResizeMode(QHeaderView::Fixed);
        horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
        horizontalHeader()->setSectionResizeMode(2, QHeaderView::Stretch);
        horizontalHeader()->setDefaultAlignment(Qt::AlignLeft | Qt::AlignVCenter);
        horizontalHeader()->setHighlightSections(false);
        verticalHeader()->hide();
        verticalHeader()->setMinimumSectionSize(std::max(28, fontMetrics().height() + 8));
        verticalHeader()->setSectionResizeMode(QHeaderView::Fixed);

        int first = 0;
        for (int row = 0; row < rowCount(); ++row)
        {
            const auto& entry = entries.at(row);
            setItem(row, 0, new QTableWidgetItem(entry.scope));
            setItem(row, 1, new QTableWidgetItem(entry.action));
            setItem(row, 2, new QTableWidgetItem(entry.keys));
            if (row + 1 < rowCount() && entries.at(row + 1).scope == entry.scope) { continue; }

            auto* scope = item(first, 0);
            scope->setTextAlignment(Qt::AlignLeft | Qt::AlignTop);
            auto font = this->font();
            font.setBold(true);
            scope->setFont(font);
            scope->setForeground(palette().highlight());
            if (row > first) { setSpan(first, 0, row + 1 - first, 1); }
            first = row + 1;
        }
    }

    QSize sizeHint() const override
    {
        const int rows_height = rowCount() * verticalHeader()->minimumSectionSize();
        return {std::max(550, fontMetrics().height() * 30), rows_height + horizontalHeader()->sizeHint().height() + 2 * frameWidth()};
    }

   protected:
    void resizeEvent(QResizeEvent* event) override
    {
        QTableWidget::resizeEvent(event);
        // 缩窄时给组合键和鼠标说明多留一点宽度，按换行后的内容计算行高。
        const int available = viewport()->width() - columnWidth(0);
        setColumnWidth(1, available * 45 / 100);
        for (int row = 0; row < rowCount(); ++row)
        {
            setRowHeight(row, std::max(verticalHeader()->minimumSectionSize(), sizeHintForRow(row)));
        }
    }
};
}

static void show_shortcuts_dialog(QWidget* parent, const QList<shortcut_entry>& entries)
{
    QDialog dialog(parent);
    dialog.setObjectName("shortcut_dialog");
    dialog.setWindowTitle("快捷键");

    auto* layout = setup_dialog_layout(&dialog);
    auto* table = new shortcut_table(entries, &dialog);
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
    const QSize available = dialog.screen()->availableGeometry().size() * 0.9;
    dialog.resize(dialog.sizeHint().boundedTo(available));
    dialog.exec();
}

void install_shortcuts(QWidget* parent, const QList<shortcut_entry>& gallery)
{
    auto* action = parent->addAction("快捷键", QKeySequence(Qt::Key_Question), parent, [parent, gallery]()
    {
        // 同一范围的条目须相邻，表格会合并它们的范围单元格。
        show_shortcuts_dialog(parent, gallery + preview_shortcuts() + common_shortcuts());
    });
    action->setObjectName("show_shortcuts");
}
