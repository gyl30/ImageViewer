#include <QApplication>
#include <QImageReader>
#include <QFileInfo>
#include <QCommandLineParser>
#include <QIcon>
#include <QLibraryInfo>
#include <QTranslator>
#include "common_types.h"
#include "main_window.h"
#include "shared_preferences.h"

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
    parser.addPositionalArgument("路径", "打开图片或文件夹", "[路径]");
    parser.process(app);
    const auto paths = parser.positionalArguments();
    if (paths.size() > 1) { parser.showHelp(2); }

    import_shared_preferences();
    main_window w;
    w.show();
    if (!paths.isEmpty()) { w.open_path(QFileInfo(paths.first()).absoluteFilePath()); }

    const int result = QApplication::exec();
    export_shared_preferences();
    return result;
}
