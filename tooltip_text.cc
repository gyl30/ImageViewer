#include <QTextDocument>
#include "tooltip_text.h"

QString literal_tooltip(const QString& text)
{
    return Qt::mightBeRichText(text) ? Qt::convertFromPlainText(text) : text;
}
