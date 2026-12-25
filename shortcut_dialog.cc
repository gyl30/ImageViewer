#include "shortcut_dialog.h"

#include <QDialog>
#include <QDialogButtonBox>
#include <QHeaderView>
#include <QTableWidget>
#include <QTableWidgetItem>
#include <QVBoxLayout>

QList<shortcut_entry> preview_shortcuts()
{
    return {{"预览", "上一张 / 下一张", "H / L 或 ← / →"},
            {"预览", "返回图库", "Q / Esc"},
            {"预览", "放大 / 缩小", "+ / - 或 Ctrl+滚轮"},
            {"预览", "适应窗口 / 1:1 / 适应宽度", "Ctrl+0 / 1 / 2"},
            {"预览", "上一张 / 下一张", "Backspace / Space"},
            {"预览", "首张 / 末张", "Home / End"},
            {"预览", "后退 / 前进翻图", "鼠标侧键"},
            {"预览", "左转 / 右转", "Ctrl+L / Ctrl+R"},
            {"预览", "水平 / 垂直翻转", "Ctrl+H / Ctrl+Shift+H"},
            {"预览", "幻灯片", "F5"},
            {"预览", "全屏", "F11 / F"},
            {"预览", "移到回收站", "Delete"}};
}

void show_shortcuts_dialog(QWidget* parent, const QList<shortcut_entry>& entries)
{
    QDialog dialog(parent);
    dialog.setWindowTitle("快捷键");
    dialog.resize(600, 480);

    auto* layout = new QVBoxLayout(&dialog);
    auto* table = new QTableWidget(entries.size(), 3, &dialog);
    table->setHorizontalHeaderLabels({"范围", "操作", "快捷键"});
    table->verticalHeader()->hide();
    table->setEditTriggers(QAbstractItemView::NoEditTriggers);
    table->setSelectionMode(QAbstractItemView::NoSelection);
    table->setAlternatingRowColors(true);
    table->setShowGrid(false);
    table->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
    table->horizontalHeader()->setSectionResizeMode(1, QHeaderView::Stretch);
    table->horizontalHeader()->setSectionResizeMode(2, QHeaderView::ResizeToContents);
    table->horizontalHeader()->setStretchLastSection(false);
    for (qsizetype row = 0; row < entries.size(); ++row)
    {
        const auto& entry = entries.at(row);
        table->setItem(static_cast<int>(row), 0, new QTableWidgetItem(entry.scope));
        table->setItem(static_cast<int>(row), 1, new QTableWidgetItem(entry.action));
        table->setItem(static_cast<int>(row), 2, new QTableWidgetItem(entry.keys));
    }
    layout->addWidget(table);
    auto* buttons = new QDialogButtonBox(QDialogButtonBox::Close, &dialog);
    QObject::connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
    QObject::connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
    layout->addWidget(buttons);
    dialog.exec();
}
