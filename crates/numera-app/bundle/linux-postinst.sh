#!/bin/sh
# After installing the .deb or .rpm: make the file types and their icons known (numera-mime.xml).
update-mime-database /usr/share/mime >/dev/null 2>&1 || true
gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
exit 0
