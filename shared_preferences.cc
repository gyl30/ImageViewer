#include "shared_preferences.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSaveFile>
#include <QSettings>
#include <QStandardPaths>
#include <optional>
#include <utility>

namespace
{
const QStringList sort_keys{"Name", "Modified", "Size"};
const QStringList view_modes{"Fit", "Actual", "Width"};

QString settings_path()
{
#ifdef Q_OS_WIN
    return QDir::fromNativeSeparators(qEnvironmentVariable("APPDATA")) + "/gyl30/imageviewer-rs/config/settings.json";
#elif defined(Q_OS_MACOS)
    return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/io.github.gyl30.imageviewer-rs/settings.json";
#else
    return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/imageviewer-rs/settings.json";
#endif
}

std::optional<QJsonObject> read_settings()
{
    QFile file(settings_path());
    if (!file.exists()) { return QJsonObject{}; }
    if (!file.open(QIODevice::ReadOnly)) { return std::nullopt; }
    const auto document = QJsonDocument::fromJson(file.readAll());
    if (!document.isObject()) { return std::nullopt; }
    return document.object();
}
}

void prune_recent_paths(QStringList& paths, bool folders)
{
    QStringList live;
    for (const auto& path : std::as_const(paths))
    {
        if (live.contains(path)) { continue; }
        const QFileInfo info(path);
        if (folders ? info.isDir() : info.isFile()) { live.append(path); }
        if (live.size() == kMaxRecentPaths) { break; }
    }
    paths.swap(live);
}

void import_shared_preferences()
{
    const auto data = read_settings();
    if (!data) { return; }
    const auto& root = *data;
    QSettings settings("gyl30", "ImageViewer");
    const auto update = [&settings](const QString& key, auto value)
    {
        if (!settings.contains(key) || settings.value(key).value<decltype(value)>() != value)
        {
            settings.setValue(key, value);
        }
    };
    if (root["dark"].isBool()) { update("main_window/dark_theme", root["dark"].toBool()); }
    if (root["last_dir"].isString()) { update("main_window/last_open_dir", root["last_dir"].toString()); }
    const bool migrated = settings.value("main_window/shared_preferences").toBool();
    const auto import_recent = [&](const QString& name, const QString& key, bool folder)
    {
        if (!root[name].isArray()) { return; }
        QStringList merged;
        for (const auto& item : root[name].toArray())
        {
            if (item.isString()) { merged.append(item.toString()); }
        }
        if (!migrated) { merged += settings.value(key).toStringList(); }
        prune_recent_paths(merged, folder);
        update(key, merged);
    };
    import_recent("folders", "main_window/recent_folder_paths", true);
    import_recent("images", "main_window/recent_image_paths", false);
    const auto sort = root["sort"].toObject();
    if (const auto key = sort_keys.indexOf(sort["key"].toString()); key >= 0)
    {
        update("main_window/sort_mode", static_cast<int>(key));
    }
    if (sort["descending"].isBool()) { update("main_window/sort_descending", sort["descending"].toBool()); }
    const auto preview = root["preview"].toObject();
    if (const auto mode = view_modes.indexOf(preview["mode"].toString()); mode >= 0)
    {
        update("viewer_window/view_mode", static_cast<int>(mode));
    }
    if (const double seconds = preview["seconds"].toDouble(); seconds >= 0.1 && seconds <= 60)
    {
        update("viewer_window/slideshow_interval_ms", qRound(seconds * 1000));
    }
    if (preview["looping"].isBool()) { update("viewer_window/slideshow_loop_enabled", preview["looping"].toBool()); }
}

void export_shared_preferences()
{
    auto data = read_settings();
    if (!data) { return; }
    auto& root = *data;
    QSettings settings("gyl30", "ImageViewer");
    root["dark"] = settings.value("main_window/dark_theme").toBool();
    root["last_dir"] = settings.value("main_window/last_open_dir").toString();
    root["folders"] = QJsonArray::fromStringList(settings.value("main_window/recent_folder_paths").toStringList());
    root["images"] = QJsonArray::fromStringList(settings.value("main_window/recent_image_paths").toStringList());
    root["sort"] = QJsonObject{
        {"key", sort_keys.value(settings.value("main_window/sort_mode").toInt(), "Name")},
        {"descending", settings.value("main_window/sort_descending").toBool()}};
    auto preview = root["preview"].toObject();
    preview["mode"] = view_modes.value(settings.value("viewer_window/view_mode").toInt(), "Fit");
    preview["looping"] = settings.value("viewer_window/slideshow_loop_enabled").toBool();
    const int interval = settings.value("viewer_window/slideshow_interval_ms", 3000).toInt();
    preview["seconds"] = interval >= 100 && interval <= 60000 ? interval / 1000.0 : 3;
    root["preview"] = preview;

    const QString path = settings_path();
    if (!QDir().mkpath(QFileInfo(path).absolutePath())) { return; }
    QSaveFile file(path);
    const QByteArray json = QJsonDocument(root).toJson();
    if (file.open(QIODevice::WriteOnly) && file.write(json) == json.size() && file.commit())
    {
        settings.setValue("main_window/shared_preferences", true);
    }
}
