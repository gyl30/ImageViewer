#include <QActionGroup>
#include <QApplication>
#include <QColor>
#include <QFile>
#include <QFont>
#include <QMenu>
#include <QPalette>
#include <QSettings>
#include <QString>
#include <QStyle>
#include <array>
#include <utility>
#include "app_theme.h"

namespace
{
struct theme_colors
{
    const char* surface;
    const char* raised;
    const char* text;
    const char* muted_text;
    const char* disabled_text;
    const char* border;
    const char* scrollbar;
    const char* accent;
    const char* on_accent;
};

// 正文与次要文字对背景的对比度不低于 4.5:1，滚动条滑块不低于 3:1。
constexpr theme_colors kLight = {"#f4f6f8", "#e7ecf2", "#28374a", "#5b6a7e", "#8491a3", "#ccd5e0", "#7f8c9e", "#246fc4", "#ffffff"};
constexpr theme_colors kDark = {"#191d24", "#282f3a", "#e6ecf5", "#a2adbf", "#68768a", "#3c4758", "#68768a", "#65adff", "#10151e"};

constexpr theme_colors kXP = {"#ece9d8", "#f6f5ed", "#000000", "#4d4d4d", "#8a877b", "#aca899", "#7794cd", "#316ac5", "#ffffff"};
constexpr theme_colors kMac = {"#e8e8e8", "#f6f6f6", "#000000", "#505050", "#8a8a8a", "#b0b0b0", "#677f9b", "#2f6fcc", "#ffffff"};

struct theme_entry
{
    app_theme theme;
    const char* key;
    const char* label;
    theme_colors colors;
    const char* classic_style;
};

constexpr std::array<theme_entry, 4> kThemes{{
    {app_theme::light, "light", "浅色", kLight, nullptr},
    {app_theme::dark, "dark", "深色", kDark, nullptr},
    {app_theme::xp, "xp", "Windows XP", kXP, ":/style/xp.qss"},
    {app_theme::mac, "mac", "Mac OS X 10.6", kMac, ":/style/mac.qss"},
}};
constexpr auto kClassicTheme = "main_window/classic_theme";
constexpr auto kDarkTheme = "main_window/dark_theme";
constexpr auto kPreviousClassic = "main_window/previous_classic_theme";
constexpr auto kSystemDark = "main_window/last_system_dark";

std::optional<app_theme> classic_theme(const QString& key)
{
    for (const auto& entry : kThemes)
    {
        if (entry.classic_style && key == entry.key) { return entry.theme; }
    }
    return std::nullopt;
}

app_theme active_theme = app_theme::light;

QPalette make_palette(const theme_colors& colors, bool dark)
{
    QPalette palette = QApplication::style()->standardPalette();
    palette.setColor(QPalette::Window, QColor(colors.surface));
    palette.setColor(QPalette::Base, QColor(colors.surface));
    palette.setColor(QPalette::AlternateBase, QColor(colors.raised));
    palette.setColor(QPalette::Text, QColor(colors.text));
    palette.setColor(QPalette::WindowText, QColor(colors.text));
    palette.setColor(QPalette::ButtonText, QColor(colors.text));
    palette.setColor(QPalette::PlaceholderText, QColor(colors.muted_text));
    palette.setColor(QPalette::Mid, QColor(colors.border));
    palette.setColor(QPalette::Highlight, QColor(colors.accent));
    palette.setColor(QPalette::HighlightedText, QColor(colors.on_accent));
    palette.setColor(QPalette::Disabled, QPalette::Text, QColor(colors.disabled_text));
    palette.setColor(QPalette::Disabled, QPalette::ButtonText, QColor(colors.disabled_text));
    if (dark)
    {
        palette.setColor(QPalette::Button, QColor("#222831"));
        palette.setColor(QPalette::ToolTipBase, QColor(colors.raised));
        palette.setColor(QPalette::ToolTipText, QColor(colors.text));
    }
    return palette;
}

QString make_style_sheet(const theme_colors& colors, const QPalette& palette)
{
    QString style = QStringLiteral(
        "QToolTip { color: @tooltip_text; background-color: @tooltip_base; border: 1px solid @border; padding: 4px; }"
        "QMenu { min-width: 136px; background-color: @surface; color: @text; border: 1px solid @border; padding: 4px; }"
        "QMenu::item { background: transparent; color: @text; padding: 7px 24px 7px 14px; }"
        "QMenu#preview_context::item { padding-left: 6px; }"
        "QMenu::item:selected { background-color: @accent; color: @on_accent; }"
        "QMenu::item:disabled { color: @disabled; }"
        "QMenu::separator { height: 1px; background: @border; margin: 4px 8px; }"
        "QStatusBar { background-color: @surface; color: @text; border-top: 1px solid @border; padding: 0; margin: 0; }"
        "QStatusBar::item { border: none; }"
        "QStatusBar QLabel { padding: 0 8px; margin: 0; }"
        "QStatusBar QProgressBar { background: @surface; border: none; border-radius: 4px; margin: 0 8px; padding: 0; }"
        "QStatusBar QProgressBar::chunk { background-color: @accent; border-radius: 4px; }"
        "QScrollBar:vertical { background: @surface; width: 10px; margin: 0; border: none; }"
        "QScrollBar:horizontal { background: @surface; height: 10px; margin: 0; border: none; }"
        "QScrollBar::handle:vertical { background: @scrollbar; min-height: 28px; border-radius: 3px; margin: 0 2px; }"
        "QScrollBar::handle:horizontal { background: @scrollbar; min-width: 28px; border-radius: 3px; margin: 2px 0; }"
        "QScrollBar::handle:vertical:hover, QScrollBar::handle:horizontal:hover { background: @accent; }"
        "QScrollBar::handle:vertical:disabled, QScrollBar::handle:horizontal:disabled { background: transparent; border: none; }"
        "QScrollBar:vertical:disabled { background: @surface; margin: 0; }"
        "QScrollBar::add-line:vertical:disabled, QScrollBar::sub-line:vertical:disabled { height: 0; background: @surface; border: none; border-radius: 0; }"
        "QScrollBar::up-arrow:vertical:disabled, QScrollBar::down-arrow:vertical:disabled { image: none; }"
        "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; border: none; }"
        "QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal { width: 0; border: none; }"
        "QScrollBar::add-page, QScrollBar::sub-page { background: transparent; }"
        "QAbstractScrollArea::corner { background: @surface; }"
        "QPushButton { background: @raised; color: @text; border: 1px solid @border; border-radius: 5px; padding: 6px 16px; }"
        "QPushButton:hover, QPushButton:focus { border-color: @accent; }"
        "QPushButton:pressed { background: @border; }"
        "QPushButton:disabled { color: @disabled; }"
        "QDialog#shortcut_dialog, QDialog#open_dialog { background: @border; }"
        "QWidget#dialog_body { background: @surface; }"
        "QDialog#open_dialog QLineEdit { color: @text; background: @surface; padding: 3px; border: 1px solid @border; }"
        "QDialog#open_dialog QLineEdit:focus { border-color: @accent; }"
        "QDialog#open_dialog QListView { color: @text; background: @surface; border: 1px solid @border; }"
        "QListView#open_entries::item { padding: 5px 8px; }"
        "QListView#open_entries::item:selected { color: @on_accent; background: @accent; }"
        "QLabel#dialog_title { font-weight: bold; color: @text; }"
        "QTableWidget#shortcut_table { color: @text; background: @surface; border: 1px solid @border; }"
        "QTableWidget#shortcut_table::item { padding: 4px 8px; }"
        "QTableWidget#shortcut_table QLabel#keycap { color: @text; background: @raised; border: 1px solid @border;"
        "border-radius: 4px; padding: 1px 6px; }"
        "QHeaderView::section { background: @surface; color: @muted; border: none; border-bottom: 1px solid @border; padding: 6px 8px; }"
        "QLabel#empty_title { font-size: 13pt; }"
        "QLabel#empty_hint { color: @muted; }");
    const std::pair<const char*, QString> tokens[] = {
        {"@tooltip_text", palette.color(QPalette::ToolTipText).name()},
        {"@tooltip_base", palette.color(QPalette::ToolTipBase).name()},
        {"@surface", colors.surface},
        {"@raised", colors.raised},
        {"@text", colors.text},
        {"@muted", colors.muted_text},
        {"@disabled", colors.disabled_text},
        {"@border", colors.border},
        {"@scrollbar", colors.scrollbar},
        {"@on_accent", colors.on_accent},
        {"@accent", colors.accent}};
    for (const auto& [token, value] : tokens)
    {
        style.replace(QLatin1String(token), value);
    }
    return style;
}
}

app_theme current_theme() { return active_theme; }

app_theme saved_theme()
{
    const QSettings settings("gyl30", "ImageViewer");
    if (auto theme = classic_theme(settings.value(kClassicTheme).toString())) { return *theme; }
    if (settings.value(kDarkTheme, QApplication::palette().base().color().lightness() < 128).toBool())
    {
        return app_theme::dark;
    }
    return classic_theme(settings.value(kPreviousClassic).toString()).value_or(app_theme::light);
}

std::optional<app_theme> system_theme_changed(bool dark)
{
    QSettings settings("gyl30", "ImageViewer");
    const auto previous = settings.value(kSystemDark);
    if (previous.isValid() && previous.toBool() == dark) { return std::nullopt; }
    settings.setValue(kSystemDark, dark);
    if (dark)
    {
        if (current_theme() == app_theme::dark) { return std::nullopt; }
        return app_theme::dark;
    }
    const auto restore = classic_theme(settings.value(kPreviousClassic).toString());
    if (!previous.isValid() && !restore) { return std::nullopt; }
    settings.setValue(kDarkTheme, false);
    if (current_theme() != app_theme::dark) { return std::nullopt; }
    return restore.value_or(app_theme::light);
}

void apply_app_theme(std::optional<app_theme> selection)
{
    const auto theme = selection ? *selection : saved_theme();
    const auto& entry = kThemes.at(static_cast<size_t>(theme));
    const QPalette palette = make_palette(entry.colors, theme == app_theme::dark);
    QString style = make_style_sheet(entry.colors, palette);
    if (entry.classic_style)
    {
        QFile file(entry.classic_style);
        if (!file.open(QIODevice::ReadOnly)) { return; }
        style += QString::fromUtf8(file.readAll());
    }

    static const QFont default_font = QApplication::font();
    QFont font = default_font;
    if (theme == app_theme::xp)
    {
        font.setFamilies({"Tahoma", "Noto Sans", "Noto Sans CJK SC", "Microsoft YaHei"});
    }
    if (theme == app_theme::mac)
    {
        font.setFamilies({"Lucida Grande", "Helvetica Neue", "PingFang SC", "Noto Sans", "Noto Sans CJK SC", "Microsoft YaHei"});
    }
    if (entry.classic_style) { font.setPointSize(10); }
    active_theme = theme;
    QApplication::setFont(font);
    QApplication::setPalette(palette);
    qApp->setStyleSheet(style);

    QSettings settings("gyl30", "ImageViewer");
    if (theme != app_theme::dark)
    {
        if (settings.contains(kPreviousClassic)) { settings.remove(kPreviousClassic); }
    }
    else if (settings.contains(kClassicTheme))
    {
        settings.setValue(kPreviousClassic, settings.value(kClassicTheme));
    }
    if (entry.classic_style)
    {
        if (settings.value(kClassicTheme).toString() != entry.key) { settings.setValue(kClassicTheme, entry.key); }
    }
    else
    {
        if (settings.contains(kClassicTheme)) { settings.remove(kClassicTheme); }
        const bool dark = theme == app_theme::dark;
        if (selection || (dark && !settings.contains(kDarkTheme))) { settings.setValue(kDarkTheme, dark); }
    }
}

// 同一个动作可供工具栏和菜单使用。只在菜单里省去装饰图标和快捷键列。
void simplify_menu_labels(QMenu& menu)
{
    for (auto* action : menu.actions())
    {
        action->setIconVisibleInMenu(false);
        action->setShortcutVisibleInContextMenu(false);
    }
}

QMenu* create_theme_menu(QWidget* parent, const std::function<void(app_theme)>& select)
{
    auto* menu = new QMenu("主题", parent);
    menu->setObjectName("theme_menu");
    auto* group = new QActionGroup(menu);
    for (const auto& entry : kThemes)
    {
        auto* action = menu->addAction(entry.label);
        action->setCheckable(true);
        group->addAction(action);
        QObject::connect(action, &QAction::triggered, menu, [select, theme = entry.theme]() { select(theme); });
        QObject::connect(menu, &QMenu::aboutToShow, action, [action, theme = entry.theme]()
        {
            action->setChecked(theme == current_theme());
        });
    }
    return menu;
}
