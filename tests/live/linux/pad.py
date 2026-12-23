"""Окно с обычным полем ввода, как в Блокноте, и полем пароля. Слушается строк JSON."""
import json
import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

GLib.set_prgname(sys.argv[1] if len(sys.argv) > 1 else "smart-keys-pad")
Gdk.set_program_class(GLib.get_prgname())


class Pad(Gtk.Window):
    def __init__(self):
        super().__init__(title="SmartKeys live test")
        self.set_default_size(700, 320)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.edit = Gtk.TextView(wrap_mode=Gtk.WrapMode.WORD, monospace=True)
        self.secret = Gtk.Entry(visibility=False, input_purpose=Gtk.InputPurpose.PASSWORD)
        box.pack_start(self.edit, True, True, 0)
        box.pack_start(self.secret, False, False, 0)
        self.add(box)
        self.connect("destroy", Gtk.main_quit)
        # Своего места на экране окно в Wayland не знает, а где над ним указатель — знает.
        self.pointer = None
        self.edit.connect("motion-notify-event", self.on_motion)
        GLib.io_add_watch(sys.stdin.fileno(), GLib.IO_IN | GLib.IO_HUP, self.on_line)
        self.show_all()
        self.present()

    def on_motion(self, _, event):
        self.pointer = [int(event.x_root), int(event.y_root)]
        return False

    def field(self, name):
        return self.secret if name == "secret" else self.edit

    def text(self, name):
        if name == "secret":
            return self.secret.get_text()
        buf = self.edit.get_buffer()
        return buf.get_text(*buf.get_bounds(), True)

    def on_line(self, *_):
        line = sys.stdin.readline()
        if not line:
            Gtk.main_quit()
            return False
        ask = json.loads(line)
        name = ask.get("field", "edit")
        answer = True
        if ask["do"] == "text":
            answer = self.text(name)
        elif ask["do"] == "fresh":
            field = self.field(name)
            (field if name == "secret" else field.get_buffer()).set_text("")
            field.grab_focus()
        elif ask["do"] == "front":
            self.present()
        elif ask["do"] == "focused":
            answer = self.has_toplevel_focus() and self.field(name).has_focus()
        elif ask["do"] == "pointer":
            answer, self.pointer = self.pointer, None
        elif ask["do"] == "start":
            # Где на экране начало текста.
            _, x, y = self.edit.get_window(Gtk.TextWindowType.TEXT).get_origin()
            answer = [x, y + 8]
        elif ask["do"] == "token":
            # Рабочий стол выдаёт его, когда человек запускает отсюда другую программу.
            context = self.get_display().get_app_launch_context()
            answer = context.get_startup_notify_id(Gio.AppInfo.create_from_commandline("true", None, 0), [])
        print(json.dumps(answer, ensure_ascii=False), flush=True)
        return True


Pad()
Gtk.main()
