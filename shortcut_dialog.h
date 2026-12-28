#ifndef SHORTCUT_DIALOG_H
#define SHORTCUT_DIALOG_H

class QWidget;

enum class shortcut_window { gallery, preview };

void install_shortcuts(QWidget* parent, shortcut_window window);

#endif
