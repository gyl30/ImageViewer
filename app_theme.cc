#include <QApplication>
#include <QColor>
#include <QPalette>
#include <QString>
#include <QStyle>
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
        "QMenu { background-color: @surface; color: @text; border: 1px solid @border; padding: 4px; }"
        "QMenu::item { background: transparent; color: @text; padding: 6px 12px; }"
        "QMenu::item:selected { background-color: @raised; color: @text; }"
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
        "QScrollBar::handle:vertical:disabled, QScrollBar::handle:horizontal:disabled { background: transparent; }"
        "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; border: none; }"
        "QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal { width: 0; border: none; }"
        "QScrollBar::add-page, QScrollBar::sub-page { background: transparent; }"
        "QAbstractScrollArea::corner { background: @surface; }"
        "QPushButton { background: @raised; color: @text; border: 1px solid @border; border-radius: 5px; padding: 6px 16px; }"
        "QPushButton:hover, QPushButton:focus { border-color: @accent; }"
        "QPushButton:pressed { background: @border; }"
        "QPushButton:disabled { color: @disabled; }"
        "QPushButton#primary_action { background: @accent; color: @on_accent; border: 2px solid @accent; padding: 7px 20px; }"
        "QPushButton#primary_action:hover, QPushButton#primary_action:focus { border-color: @text; }"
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

void apply_app_theme(bool dark)
{
    const theme_colors& colors = dark ? kDark : kLight;
    const QPalette palette = make_palette(colors, dark);
    QApplication::setPalette(palette);
    qApp->setStyleSheet(make_style_sheet(colors, palette));
}
