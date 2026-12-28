#include "app_theme.h"

#include <QApplication>
#include <QStyleHints>
#include <QWidget>

#if defined(Q_OS_LINUX) && defined(QT_DBUS_LIB)
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDBusVariant>
#endif

namespace
{
class system_theme_monitor final : public QObject
{
    Q_OBJECT

   public:
    system_theme_monitor(QWidget* parent, const std::function<void(bool)>& changed)
        : QObject(parent), changed_(changed)
    {
#if defined(Q_OS_LINUX) && defined(QT_DBUS_LIB)
        // 部分 X11 平台插件不向 QStyleHints 报告配色，优先使用桌面门户。
        auto bus = QDBusConnection::sessionBus();
        const QString service = "org.freedesktop.portal.Desktop";
        const QString path = "/org/freedesktop/portal/desktop";
        const QString interface = "org.freedesktop.portal.Settings";
        if (bus.isConnected() && bus.connect(service, path, interface, "SettingChanged", this,
                                             SLOT(setting_changed(QString,QString,QDBusVariant))))
        {
            auto query = QDBusMessage::createMethodCall(service, path, interface, "Read");
            query << QString("org.freedesktop.appearance") << QString("color-scheme");
            auto* watcher = new QDBusPendingCallWatcher(bus.asyncCall(query, 1000), this);
            connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, watcher]()
            {
                const QDBusPendingReply<QDBusVariant> reply = *watcher;
                watcher->deleteLater();
                // 订阅后收到的变化比初始查询结果更新。
                if (portal_active_) { return; }
                if (reply.isValid()) { accept_portal(reply.value().variant()); }
                if (!portal_active_) { watch_native(); }
            });
            return;
        }
#endif
        watch_native();
    }

#if defined(Q_OS_LINUX) && defined(QT_DBUS_LIB)
   private slots:
    void setting_changed(const QString& group, const QString& key, const QDBusVariant& value)
    {
        if (group == "org.freedesktop.appearance" && key == "color-scheme") { accept_portal(value.variant()); }
    }

   private:
    void accept_portal(QVariant value)
    {
        // Read 比 SettingChanged 多一层 variant。0 表示系统默认（非夜间）。
        if (value.canConvert<QDBusVariant>()) { value = value.value<QDBusVariant>().variant(); }
        if (value.typeId() != QMetaType::UInt || value.toUInt() > 2) { return; }
        portal_active_ = true;
        changed_(value.toUInt() == 1);
    }
#endif

   private:
    void watch_native()
    {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
        auto* hints = QApplication::styleHints();
        const auto update = [this](Qt::ColorScheme scheme)
        {
            if (!portal_active_ && scheme != Qt::ColorScheme::Unknown) { changed_(scheme == Qt::ColorScheme::Dark); }
        };
        connect(hints, &QStyleHints::colorSchemeChanged, this, update, Qt::QueuedConnection);
        update(hints->colorScheme());
#endif
    }

    std::function<void(bool)> changed_;
    bool portal_active_ = false;
};
}

void watch_system_theme(QWidget* parent, const std::function<void(bool)>& changed)
{
    new system_theme_monitor(parent, changed);
}

#include "system_theme.moc"
