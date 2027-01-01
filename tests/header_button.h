#ifndef IMAGEVIEWER_TESTS_HEADER_BUTTON_H
#define IMAGEVIEWER_TESTS_HEADER_BUTTON_H

#include <QAction>
#include <QToolBar>
#include <QToolButton>

inline bool header_button_fits(const QToolButton& button, const QWidget& window)
{
    const bool visible = button.isVisibleTo(&window);
    const QWidget* child = &button;
    while (auto* parent = child->parentWidget())
    {
        if (visible)
        {
            if (!parent->rect().contains(QRect(button.mapTo(parent, QPoint()), button.size()))) { return false; }
        }
        else if (auto* toolbar = qobject_cast<QToolBar*>(parent))
        {
            for (auto* action : toolbar->actions())
            {
                if (toolbar->widgetForAction(action) == child) { return !action->isVisible(); }
            }
            return false;
        }
        if (parent == &window) { return visible; }
        child = parent;
    }
    return false;
}

#endif
