#!/bin/sh
# install-check.sh <folder>: installs the .deb in <folder>, checks its file types, opens a made-up cheat file with
# the installed Mistel in a hidden X server and checks that it opens in a tab, and that a second start hands its
# file to the same window and ends; removes the package and checks that nothing is left; then starts the AppImage
# the same way. The App release workflow runs it on Ubuntu; needs sudo.
set -eu
here=$(cd "$(dirname "$0")" && pwd)

# The tools first, then the whole check again in a hidden X server with its own session bus, which the hand-over
# from a second start to the open window goes through.
if [ -z "${MISTEL_CHECK_INSIDE:-}" ]; then
  # desktop-file-utils builds the list of which program opens which type, as on every Linux desktop.
  sudo apt-get install -y -qq desktop-file-utils xvfb dbus > /dev/null
  MISTEL_CHECK_INSIDE=1 exec xvfb-run -a dbus-run-session -- sh "$0" "$@"
fi
# Software rendering, as the runner has no GPU; X11 even where a Wayland display is around.
export WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11

folder=$(cd "$1" && pwd)
demo=$(mktemp -d)
fail() { echo "::error::$1"; if [ -f "$demo/app.log" ]; then cat "$demo/app.log"; fi; exit 1; }
check() { if eval "$1"; then echo "ok: $2"; else fail "$2"; fi; }

cheat() {
  cat > "$demo/$1" <<'EOF'
format = "mncf/1"
name = "Lumen Drift cheats"

[game]
platform = "switch"
id = "0100000000ABC000"
EOF
}
cheat lumen-drift.mncf
type_of() { gio info --attributes=standard::content-type "$1" | sed -n 's/.*standard::content-type: //p'; }

# Mistel keeps its open tabs in the webview's local storage.
profile="${XDG_DATA_HOME:-$HOME/.local/share}/io.github.davdxpx.mistel"
tab() {
  i=0
  while [ $i -lt 45 ]; do
    if python3 "$here/in_local_storage.py" "$profile" "$1"; then return 0; fi
    sleep 1; i=$((i + 1))
  done
  return 1
}

# Starts a program with a made-up cheat file, then again with a second one. New names each time, as the tabs of an
# earlier run come back.
opens() {
  id=$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')
  cheat "lumen-drift-$id.mncf"
  cheat "night-tide-$id.mncf"
  "$1" "$demo/lumen-drift-$id.mncf" > "$demo/app.log" 2>&1 &
  pid=$!
  check "tab lumen-drift-$id.mncf" "$2 starts with a cheat file and opens it in a tab"
  check "timeout 30 '$1' '$demo/night-tide-$id.mncf' >> '$demo/app.log' 2>&1" \
    'a second start hands its file to the open window and ends'
  check "tab night-tide-$id.mncf" 'the handed file is open in a tab too'
  check "kill -0 $pid" "$2 is still running"
  kill $pid
  wait $pid || true
}

sudo apt-get install -y -qq "$folder"/*.deb > /dev/null
check '[ -x /usr/bin/mistel ]' '/usr/bin/mistel is installed'
check 'grep -q "^Exec=mistel %F" /usr/share/applications/Mistel.desktop' 'the desktop entry passes files to Mistel'
check '[ "$(type_of "$demo/lumen-drift.mncf")" = application/x-mncf ]' '.mncf files are application/x-mncf'
check 'gio mime application/x-mncf | tee /dev/stderr | grep -q Mistel.desktop' 'Mistel opens application/x-mncf'
check 'gio mime application/x-mncp | grep -q Mistel.desktop' 'Mistel opens application/x-mncp'
opens /usr/bin/mistel 'the installed Mistel'
sudo apt-get remove -y -qq mistel > /dev/null
for f in /usr/bin/mistel /usr/share/applications/Mistel.desktop /usr/share/mime/packages/mistel.xml /usr/lib/Mistel; do
  check "[ ! -e $f ]" "$f is gone"
done
check '[ "$(type_of "$demo/lumen-drift.mncf")" != application/x-mncf ]' 'the file type is gone'

appimage=$(ls "$folder"/*.AppImage)
chmod +x "$appimage"
export APPIMAGE_EXTRACT_AND_RUN=1
opens "$appimage" 'the AppImage'

echo 'install-check: the .deb installs, opens cheat files in one window and goes away cleanly, and the AppImage does the same'
