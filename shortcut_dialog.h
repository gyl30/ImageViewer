#ifndef SHORTCUT_DIALOG_H
#define SHORTCUT_DIALOG_H

#include <QList>
#include <QString>

class QWidget;

struct shortcut_entry
{
    QString scope;
    QString action;
    QString keys;
};

QList<shortcut_entry> preview_shortcuts();
QList<shortcut_entry> common_shortcuts();
// 同一范围的条目须相邻，表格会合并它们的范围单元格。
void show_shortcuts_dialog(QWidget* parent, const QList<shortcut_entry>& entries);

#endif
