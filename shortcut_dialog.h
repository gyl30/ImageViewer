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
void install_shortcuts(QWidget* parent, const QList<shortcut_entry>& gallery = {});

#endif
