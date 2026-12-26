#ifndef TOOLTIP_TEXT_H
#define TOOLTIP_TEXT_H

#include <QString>

// 提示框会把像 HTML 的内容当作富文本；返回能按原文显示的提示内容。
QString literal_tooltip(const QString& text);

#endif
