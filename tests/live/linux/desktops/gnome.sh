# GNOME в Wayland: чего не хватает чистой системе (см. `image.sh`).
apt-get install -qq -y --no-install-recommends ubuntu-desktop-minimal gnome-keyring libpam-gnome-keyring \
    ibus ibus-gtk3 ibus-gtk4 network-manager yaru-theme-gtk yaru-theme-icon >/dev/null
# До Ubuntu 24.10 терминал был другой.
for terminal in ptyxis gnome-terminal; do
    apt-get install -qq -y --no-install-recommends $terminal >/dev/null 2>&1 && break
done
cat > /etc/gdm3/custom.conf <<'END'
[daemon]
AutomaticLoginEnable=true
AutomaticLogin=tester
END
cat > /usr/share/glib-2.0/schemas/99_tests.gschema.override <<'END'
[org.gnome.desktop.input-sources]
sources=[('xkb', 'us'), ('xkb', 'ru')]
[org.gnome.desktop.session]
idle-delay=uint32 0
[org.gnome.shell]
welcome-dialog-last-shown-version='99'
END
glib-compile-schemas /usr/share/glib-2.0/schemas
