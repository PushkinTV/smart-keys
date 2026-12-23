"""GNOME в сеансе Xorg. Он есть до GNOME 48 и нужен, например, старым видеокартам NVIDIA."""
from desktops import gnome
from shell import layout_stays, overview, own_places, password_window


class Desktop(gnome.Desktop):
    own = [own_places, overview, layout_stays, password_window]
    #: Окна и раскладку видно и так. Расширение нужно, чтобы её переключать.
    works_without_extension = True
