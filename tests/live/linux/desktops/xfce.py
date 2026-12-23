"""Xfce."""
from desktops.xorg import InXorg
from shell import layout_stays


class Desktop(InXorg):
    terminal = ["xfce4-terminal", "--disable-server", "-x"]
    own = [layout_stays]
