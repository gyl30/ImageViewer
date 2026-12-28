#include "shortcut_dialog.h"

#include <algorithm>
#include <QDialog>
#include <QDialogButtonBox>
#include <QHeaderView>
#include <QIcon>
#include <QPushButton>
#include <QScreen>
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

QList<shortcut_entry> common_shortcuts()
{
    return {{"通用", "复制图片路径", "Ctrl+C"}, {"通用", "打开右键菜单", "Shift+F10"}, {"通用", "显示快捷键", "F1"}};
}

void show_shortcuts_dialog(QWidget* parent, const QList<shortcut_entry>& entries)
{
    QDialog dialog(parent);
    dialog.setWindowTitle("快捷键");

    auto* layout = new QVBoxLayout(&dialog);
    auto* table = new QTableWidget(entries.size(), 3, &dialog);
    table->setHorizontalHeaderLabels({"范围", "操作", "快捷键"});
    table->verticalHeader()->hide();
    table->setEditTriggers(QAbstractItemView::NoEditTriggers);
    table->setSelectionMode(QAbstractItemView::NoSelection);
    table->setFocusPolicy(Qt::NoFocus);
    table->setFrameShape(QFrame::NoFrame);
    table->setStyleSheet("QTableWidget::item { padding: 5px; }");
    table->setShowGrid(false);
    table->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
    table->horizontalHeader()->setSectionResizeMode(1, QHeaderView::Stretch);
    table->horizontalHeader()->setSectionResizeMode(2, QHeaderView::ResizeToContents);
    table->horizontalHeader()->setStretchLastSection(false);
    table->horizontalHeader()->setDefaultAlignment(Qt::AlignLeft | Qt::AlignVCenter);
    table->horizontalHeader()->setHighlightSections(false);
    table->verticalHeader()->setDefaultSectionSize(28);
    int scope_start = 0;
    for (qsizetype row = 0; row < entries.size(); ++row)
    {
        const auto& entry = entries.at(row);
        table->setItem(static_cast<int>(row), 0, new QTableWidgetItem(entry.scope));
        table->setItem(static_cast<int>(row), 1, new QTableWidgetItem(entry.action));
        table->setItem(static_cast<int>(row), 2, new QTableWidgetItem(entry.keys));
        if (row + 1 == entries.size() || entries.at(row + 1).scope != entry.scope)
        {
            const int count = static_cast<int>(row) + 1 - scope_start;
            table->item(scope_start, 0)->setTextAlignment(Qt::AlignLeft | Qt::AlignTop);
            if (count > 1)
            {
                table->setSpan(scope_start, 0, count, 1);
            }
            scope_start += count;
        }
    }
    layout->addWidget(table);
    auto* buttons = new QDialogButtonBox(QDialogButtonBox::Close, &dialog);
    auto* close_button = buttons->button(QDialogButtonBox::Close);
    close_button->setText("关闭");
    close_button->setIcon(QIcon());
    QObject::connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
    QObject::connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
    layout->addWidget(buttons);
    // 屏幕放得下时完整显示，无需滚动。
    const int content_height = table->verticalHeader()->length() + table->horizontalHeader()->sizeHint().height() +
                               buttons->sizeHint().height() + 3 * layout->spacing() + layout->contentsMargins().top() +
                               layout->contentsMargins().bottom();
    dialog.resize(600, std::min(content_height, dialog.screen()->availableGeometry().height() * 9 / 10));
    dialog.exec();
}
