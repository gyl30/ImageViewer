#include <QApplication>
#include <QImageReader>
#include <QCommandLineParser>
#include <QIcon>
#include <QLibraryInfo>
#include <QTranslator>
#include "common_types.h"
#include "main_window.h"

int main(int argc, char *argv[])
{
    QImageReader::setAllocationLimit(kQtImageReaderAllocMB);

    QApplication app(argc, argv);
    QApplication::setApplicationName("ImageViewer");
    QApplication::setApplicationVersion(IMAGEVIEWER_VERSION);
    QApplication::setDesktopFileName("io.github.gyl30.ImageViewer");
    QApplication::setWindowIcon(QIcon(":/icons/app.svg"));

    // 界面为中文，Qt 自带的对话框文字也尽量使用中文；未安装翻译时保持原样。
    QTranslator qt_translator;
    if (qt_translator.load("qtbase_zh_CN", QLibraryInfo::path(QLibraryInfo::TranslationsPath)))
    {
        QApplication::installTranslator(&qt_translator);
    }

    QCommandLineParser parser;
    parser.setApplicationDescription("轻量瀑布流图片浏览器");
    parser.addHelpOption();
    parser.addVersionOption();
    parser.process(app);

    main_window w;
    w.show();

    return QApplication::exec();
}
