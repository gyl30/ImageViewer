"""检查隔离桌面中的控件名称，并通过 AT-SPI 执行按钮操作。"""

import os
import sys
import time

import dbus

ACCESSIBLE = "org.a11y.atspi.Accessible"
PROPERTIES = "org.freedesktop.DBus.Properties"
BUTTON = 43


def buttons(bus, name, path):
    node = bus.get_object(name, path, introspect=False)
    if node.GetRole(dbus_interface=ACCESSIBLE) == BUTTON:
        yield node.Get(ACCESSIBLE, "Name", dbus_interface=PROPERTIES), node
    for child in node.GetChildren(dbus_interface=ACCESSIBLE):
        yield from buttons(bus, *child)


def probe(command):
    if command == "init":
        service = dbus.bus.BusConnection(sys.argv[2]).get_object("org.a11y.Bus", "/org/a11y/bus")
        for prop in ("IsEnabled", "ScreenReaderEnabled"):
            service.Set("org.a11y.Status", prop, dbus.Boolean(True), dbus_interface=PROPERTIES)
        print(service.GetAddress(dbus_interface="org.a11y.Bus"))
        return

    bus = dbus.bus.BusConnection(os.environ["AT_SPI_BUS_ADDRESS"])
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        time.sleep(0.15)
        try:
            tree = list(buttons(bus, "org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root"))
        except dbus.DBusException as error:
            detail = str(error)
            continue
        detail = [str(name) for name, _ in tree]
        if command == "gallery":
            required = ("复制图片路径", "在文件管理器中显示")
            if all(any(name.startswith(label) for name in detail) for label in required) and not any(
                name.startswith(("下一张", "返回图库", "更多", "切换到深色主题")) for name in detail
            ):
                return
        else:
            matches = [node for name, node in tree if name.startswith(command)]
            if len(matches) == 1 and matches[0].DoAction(0, dbus_interface="org.a11y.atspi.Action"):
                return
    raise SystemExit(f"无障碍检查失败 {command}，实际控件或错误为 {detail}")


if __name__ == "__main__":
    probe(sys.argv[1])
