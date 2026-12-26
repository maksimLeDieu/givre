#!/bin/sh
# installer.sh ROOT : puts the desktop files and widgets in the tree of the image
set -eu
r=${1:?usage: installer.sh ROOT}; d=$(cd "$(dirname "$0")/.." && pwd)
install -Dm755 "$d/binaires/cosmic-files-applet" "$r/usr/local/bin/cosmic-files-applet"
install -Dm755 "$d/binaires/givre-widgets" "$r/usr/bin/givre-widgets"
install -Dm644 "$d/installer/givre-widgets.service" "$r/usr/lib/systemd/user/givre-widgets.service"
install -d "$r/usr/lib/systemd/user/graphical-session.target.wants"
ln -sf ../givre-widgets.service "$r/usr/lib/systemd/user/graphical-session.target.wants/givre-widgets.service"
install -Dm644 "$d/installer/org.givre.Widgets.desktop" "$r/usr/share/applications/org.givre.Widgets.desktop"
(cd "$d/installer/icones" && find usr -type f) | while read -r f; do install -Dm644 "$d/installer/icones/$f" "$r/$f"; done
