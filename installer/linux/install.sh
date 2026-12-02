#!/bin/sh
# Installs packbun for the current user (no root needed): the programs into
# ~/.local/bin, a menu entry and the icon into ~/.local/share.
# Run from the unpacked tarball: sh install.sh      Undo: sh install.sh --remove
set -e
name=packbun
from=$(dirname "$0")
dir="${XDG_BIN_HOME:-$HOME/.local/bin}"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
icons="$share/icons/hicolor/256x256/apps"
if [ "$1" = "--remove" ]; then
  rm -f "$dir/$name" "$dir/$name-gui" "$share/applications/$name.desktop" "$icons/$name.png"
  echo "Removed $name. Its cache is still in ${XDG_CACHE_HOME:-$HOME/.cache}/$name."
  exit 0
fi
mkdir -p "$dir" "$share/applications" "$icons"
for bin in "$name" "$name-gui"; do
  # Copy beside, then move, so a running program can be replaced.
  cp "$from/$bin" "$dir/$bin.new"
  chmod +x "$dir/$bin.new"
  mv -f "$dir/$bin.new" "$dir/$bin"
done
cp "$from/$name.png" "$icons/$name.png"
# Menus don't always have ~/.local/bin on their PATH, so write the full path.
sed "s|^Exec=.*|Exec=\"$dir/$name-gui\" %f|" "$from/$name.desktop" > "$share/applications/$name.desktop"
echo "Installed $dir/$name and $dir/$name-gui"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "Note: $dir is not on your PATH. Add this to your shell profile:"
     echo "  export PATH=\"$dir:\$PATH\"" ;;
esac
