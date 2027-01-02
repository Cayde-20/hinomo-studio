#!/usr/bin/env bash
# Adds Hinomo Studio to the application menu of the current user, or removes it with --remove.
set -euo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/hinomo-desktop.desktop
icon=$data/icons/hicolor/512x512/apps/hinomo-studio.png

if [[ ${1:-} == --remove ]]; then
  rm -f -- "$entry" "$icon"
  echo "Removed $entry"
  exit 0
fi
[[ $# -eq 0 ]] || { echo "Usage: $0 [--remove]" >&2; exit 2; }
[[ -x $here/hinomo-desktop ]] || { echo "Run this script from the extracted archive" >&2; exit 1; }
if [[ $here == *[%$'\n']* ]]; then
  echo "Menu entries cannot start an app from a folder whose path contains % or a line break" >&2
  exit 1
fi

# Exec values need desktop entry quoting: escape the quoted string first, then the key file value.
path=$here/hinomo-desktop
path=${path//\\/\\\\}
path=${path//\"/\\\"}
path=${path//\`/\\\`}
path=${path//\$/\\\$}
path=${path//\\/\\\\}

install -Dm644 -- "$here/hinomo-studio.png" "$icon"
mkdir -p -- "$(dirname -- "$entry")"
# The file name matches the Wayland app ID, so the desktop shows the right icon for the window.
cat > "$entry" <<EOF
[Desktop Entry]
Type=Application
Name=Hinomo Studio
GenericName=Offline Video Restoration
GenericName[ko]=오프라인 영상 복원
GenericName[zh_CN]=离线视频修复
Exec="$path"
Icon=hinomo-studio
Terminal=false
Categories=AudioVideo;Video;
StartupWMClass=hinomo-desktop
EOF
echo "Installed $entry"
