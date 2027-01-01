#ifndef IMAGEVIEWER_TESTS_FILE_DROP_H
#define IMAGEVIEWER_TESTS_FILE_DROP_H

#include <QApplication>
#include <QDragEnterEvent>
#include <QMimeData>
#include <QUrl>
#include <QWidget>

inline bool send_file_drop(QWidget& target, const QList<QUrl>& urls, QPoint position = {1, 1})
{
    QMimeData mime;
    mime.setUrls(urls);
#if QT_VERSION >= QT_VERSION_CHECK(6, 12, 0)
    const QPointF start(position);
#else
    const QPoint start(position);
#endif
    QDragEnterEvent enter(start, Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&target, &enter);
    QDropEvent drop(position, Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(&target, &drop);
    return enter.isAccepted() && drop.isAccepted();
}

#endif
