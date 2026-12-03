# Pretend tray apps on the private session bus, each on a connection of its own as
# real apps are, so a test can fill the tray. Clicks are logged to argv[2].
#   python3 faketray.py COUNT LOG
import dbus, dbus.service, dbus.mainloop.glib, os, sys
from gi.repository import GLib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
ITEM, PROPS = "org.kde.StatusNotifierItem", "org.freedesktop.DBus.Properties"
LOG = open(sys.argv[2], "a", buffering=1)


class Item(dbus.service.Object):
    def __init__(self, bus, n):
        dbus.service.Object.__init__(self, bus, "/StatusNotifierItem")
        self.n = n

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        return self.GetAll(iface)[prop]

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        # No icon name: the island draws the title's first letter, which needs no theme.
        return {"Id": f"fake{self.n}", "Title": f"{chr(65 + self.n)} fake", "Status": "Active",
                "ItemIsMenu": False, "Menu": dbus.ObjectPath("/NO_DBUSMENU")}

    @dbus.service.method(ITEM, in_signature="ii")
    def Activate(self, x, y):
        LOG.write(f"tray: activate {self.n}\n")


keep = []
for n in range(int(sys.argv[1])):
    bus = dbus.bus.BusConnection(os.environ["DBUS_SESSION_BUS_ADDRESS"])
    keep.append((bus, Item(bus, n)))
    watcher = bus.get_object("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher")
    watcher.RegisterStatusNotifierItem(bus.get_unique_name() + "/StatusNotifierItem",
                                       dbus_interface="org.kde.StatusNotifierWatcher")
GLib.MainLoop().run()
