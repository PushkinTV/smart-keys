# GNOME в сеансе Xorg: чего не хватает чистой системе (см. `image.sh`).
. "$(dirname "$0")/desktops/gnome.sh"
sed -i 's/^\[daemon\]$/&\nWaylandEnable=false/' /etc/gdm3/custom.conf
