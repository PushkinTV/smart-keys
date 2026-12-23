"""Глаза человека: читает открытое окно так же, как программа чтения с экрана (AT-SPI).

    eyes.py ИМЯ_ПРОГРАММЫ

На каждую строку JSON отвечает списком всего видимого: роль, название, текст, место на
экране и состояния. Нет окна — пустой список. `{"press": номер}` сначала нажимает элемент из
прошлого списка: в Wayland окно не знает, где оно на экране, и мышью в него не попасть.
"""
import json
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

STATES = {"on": Atspi.StateType.CHECKED, "focused": Atspi.StateType.FOCUSED, "active": Atspi.StateType.ACTIVE}
nodes = []


def visible(node):
    if node is None:
        return
    states = node.get_state_set()
    if states.contains(Atspi.StateType.SHOWING):
        box = node.get_extents(Atspi.CoordType.SCREEN)
        text = node.get_text_iface()
        nodes.append(node)
        yield {
            # Кнопку раньше называли `push button`.
            "number": len(nodes) - 1, "role": node.get_role_name().removeprefix("push "), "name": node.get_name() or "",
            "text": Atspi.Text.get_text(text, 0, -1) if text else "",
            "box": [box.x, box.y, box.width, box.height],
            **{name: states.contains(state) for name, state in STATES.items()},
        }
    for i in range(node.get_child_count()):
        yield from visible(node.get_child_at_index(i))


def press(node):
    node.get_component_iface().grab_focus()
    if node.get_action_iface() and node.get_n_actions():
        node.do_action(0)


def look(name):
    nodes.clear()
    desktop = Atspi.get_desktop(0)
    seen = []
    for i in range(desktop.get_child_count()):
        try:
            app = desktop.get_child_at_index(i)
            if app and app.get_name() == name:
                for k in range(app.get_child_count()):
                    seen += visible(app.get_child_at_index(k))
        except GLib.Error:
            pass  # окно закрылось, пока мы смотрели
    return seen


for line in sys.stdin:
    wanted = json.loads(line).get("press")
    if wanted is not None:
        press(nodes[wanted])
    # Без этого библиотека отвечает тем, что запомнила, а окно успело измениться.
    while GLib.MainContext.default().iteration(False):
        pass
    print(json.dumps(look(sys.argv[1]), ensure_ascii=False), flush=True)
