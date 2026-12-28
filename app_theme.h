#ifndef APP_THEME_H
#define APP_THEME_H

#include <functional>

class QMenu;
class QWidget;

enum class app_theme { light, dark, xp, mac };

[[nodiscard]] app_theme current_theme();
[[nodiscard]] app_theme saved_theme();
void apply_app_theme(app_theme theme);
void simplify_menu_labels(QMenu& menu);
QMenu* create_theme_menu(QWidget* parent, const std::function<void(app_theme)>& select);

#endif
