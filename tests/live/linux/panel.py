"""Панель рабочего стола: место для значков в трее и уведомления. Слушается строк JSON.
Если у рабочего стола есть своя, только смотрит, что в ней появляется."""
import json
import sys

import dbus
import dbus.lowlevel
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

WATCHER = "org.kde.StatusNotifierWatcher"
NOTES = "org.freedesktop.Notifications"
ITEM = "org.kde.StatusNotifierItem"
OURS = {"smart-keys", "SmartKeys"}  # Id значка и имя в уведомлениях
MENU = "com.canonical.dbusmenu"

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
items, notes = [], []


class Watcher(dbus.service.Object):
    def __init__(self):
        super().__init__(dbus.service.BusName(WATCHER, bus), "/StatusNotifierWatcher")

    @dbus.service.method(WATCHER, in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        name = service if not service.startswith("/") else sender
        items.append(name)
        bus.watch_name_owner(name, lambda owner: owner or name not in items or items.remove(name))

    @dbus.service.method(WATCHER, in_signature="s")
    def RegisterStatusNotifierHost(self, service):
        pass

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, _iface, name):
        return {"IsStatusNotifierHostRegistered": True, "ProtocolVersion": 0,
                "RegisteredStatusNotifierItems": dbus.Array(items, signature="s")}[name]

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        names = ["IsStatusNotifierHostRegistered", "ProtocolVersion", "RegisteredStatusNotifierItems"]
        return {name: self.Get(iface, name) for name in names}


class Notes(dbus.service.Object):
    def __init__(self):
        super().__init__(dbus.service.BusName(NOTES, bus), "/org/freedesktop/Notifications")

    @dbus.service.method(NOTES, in_signature="susssasa{sv}i", out_signature="u")
    def Notify(self, _app, _old, icon, title, text, _actions, hints, _time):
        notes.append({"title": title, "text": text, "icon": icon, "sound": "sound-name" in hints})
        return len(notes)


def ours():
    """Наши значки, которые сейчас есть в панели. В настоящей бывают и чужие."""
    names = items
    if not isinstance(watcher, Watcher):
        names = dbus.Interface(watcher, dbus.PROPERTIES_IFACE).Get(WATCHER, "RegisteredStatusNotifierItems")
    found = []
    for name in names:
        # Панели называют значок по-разному: «имя», «имя/путь», «имя@/путь».
        service, _, path = name.partition("/")
        service = service.rstrip("@")
        try:
            about = bus.get_object(service, f"/{path or 'StatusNotifierItem'}")
            if about.Get(ITEM, "Id", dbus_interface=dbus.PROPERTIES_IFACE) in OURS:
                found.append(service)
        except (dbus.DBusException, ValueError):
            pass  # программа закрылась, а панель об этом не знает — или значок ещё безымянный
    return found


def overhear():
    """Слышит всё, о чём программы просят настоящие уведомления."""
    def heard(_, message):
        said = message.get_args_list()
        if message.get_member() == "Notify" and said[0] in OURS:
            Notes.Notify(None, *said)
        # Отвечать на чужое нельзя: шина прервала бы связь.
        return dbus.lowlevel.HANDLER_RESULT_HANDLED

    ear = dbus.SessionBus(private=True)
    ear.add_message_filter(heard)
    ear.call_blocking("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus.Monitoring",
                      "BecomeMonitor", "asu", ([f"interface='{NOTES}',member='Notify'"], 0))
    return ear


def item(iface, path="/StatusNotifierItem"):
    return dbus.Interface(bus.get_object(ours()[-1], path), iface)


def menu(node=None, path=()):
    """Пункты меню: путь из названий → номер, стоит ли галочка."""
    if node is None:
        _, node = item(MENU, "/MenuBar").GetLayout(0, -1, dbus.Array([], signature="s"))
    number, about, children = node
    label = str(about.get("label", "")).replace("__", "_")
    path = (*path, label) if number else ()
    found = {" / ".join(path): [int(number), bool(about.get("toggle-state", 0) == 1)]} if label else {}
    for child in children:
        found.update(menu(child, path))
    return found


def answer(ask):
    if ask["do"] == "items":
        return len(ours())
    if ask["do"] == "notes":
        return notes
    if ask["do"] == "menu":
        return menu()
    if ask["do"] == "about":
        props = item(dbus.PROPERTIES_IFACE).GetAll(ITEM)
        return {"tip": str(props["ToolTip"][2]), "icons": [int(i[0]) for i in props["IconPixmap"]]}
    if ask["do"] == "click":
        if ask["token"]:
            item(ITEM).ProvideXdgActivationToken(ask["token"])
        item(ITEM).Activate(0, 0)
    elif ask["do"] == "choose":
        number = menu()[ask["what"]][0]
        item(MENU, "/MenuBar").Event(number, "clicked", dbus.Int32(0), dbus.UInt32(0))
    return True


def on_line(*_):
    line = sys.stdin.readline()
    if not line:
        loop.quit()
        return False
    try:
        reply = answer(json.loads(line))
    except Exception as why:  # noqa: BLE001 — без ответа тест ждал бы вечно
        reply = {"error": repr(why)}
    print(json.dumps(reply, ensure_ascii=False), flush=True)
    return True


loop = GLib.MainLoop()
watcher = bus.get_object(WATCHER, "/StatusNotifierWatcher") if bus.name_has_owner(WATCHER) else Watcher()
ear = overhear() if bus.name_has_owner(NOTES) else Notes()
GLib.io_add_watch(sys.stdin.fileno(), GLib.IO_IN | GLib.IO_HUP, on_line)
print(json.dumps("ready"), flush=True)
loop.run()
