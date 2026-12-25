#ifndef TEST_MAIN_H
#define TEST_MAIN_H

#include <QApplication>
#include <QImageReader>
#include <QTemporaryDir>
#include <QtTest>
#include "common_types.h"

template <typename test_type>
int run_isolated_test(int argc, char** argv)
{
    QTemporaryDir directory;
    for (const char* name : {"XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"})
    {
        qputenv(name, directory.path().toUtf8());
    }
    QImageReader::setAllocationLimit(kQtImageReaderAllocMB);
    QApplication app(argc, argv);
    app.setQuitOnLastWindowClosed(false);
    test_type test;
    return QTest::qExec(&test, argc, argv);
}

#endif
