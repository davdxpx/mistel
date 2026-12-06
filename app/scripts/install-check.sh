#!/bin/sh
# install-check.sh <folder>: installs the .deb in <folder>, checks its file types, opens a made-up cheat file with
# the installed Mistel in a hidden X server and checks that it keeps running, removes the package and checks that
# nothing is left; then starts the AppImage the same way. The App release workflow runs it on Ubuntu; needs sudo.
set -eu
folder=$(cd "$1" && pwd)
fail() { echo "::error::$1"; exit 1; }
check() { if eval "$1"; then echo "ok: $2"; else fail "$2"; fi; }

demo=$(mktemp -d)
cat > "$demo/lumen-drift.mncf" <<'EOF'
format = "mncf/1"
name = "Lumen Drift cheats"

[game]
platform = "switch"
id = "0100000000ABC000"
EOF
type_of() { gio info --attributes=standard::content-type "$1" | sed -n 's/.*standard::content-type: //p'; }

# Starts a program with the cheat file in a hidden X server; it must still run 10 s later.
# Software rendering, as the runner has no GPU. Shows the program's output when it did not keep running.
runs() {
  WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 LOG="$demo/app.log" xvfb-run -a sh -c \
    '"$0" "$1" > "$LOG" 2>&1 & pid=$!; sleep 10; kill -0 $pid && kill $pid' "$1" "$demo/lumen-drift.mncf" \
    || { cat "$demo/app.log"; return 1; }
}

# desktop-file-utils builds the list of which program opens which type, as on every Linux desktop.
sudo apt-get install -y -qq desktop-file-utils xvfb > /dev/null
sudo apt-get install -y -qq "$folder"/*.deb > /dev/null
check '[ -x /usr/bin/mistel ]' '/usr/bin/mistel is installed'
check 'grep -q "^Exec=mistel %F" /usr/share/applications/Mistel.desktop' 'the desktop entry passes files to Mistel'
check '[ "$(type_of "$demo/lumen-drift.mncf")" = application/x-mncf ]' '.mncf files are application/x-mncf'
check 'gio mime application/x-mncf | tee /dev/stderr | grep -q Mistel.desktop' 'Mistel opens application/x-mncf'
check 'gio mime application/x-mncp | grep -q Mistel.desktop' 'Mistel opens application/x-mncp'
check 'runs /usr/bin/mistel' 'the installed Mistel starts with a cheat file and keeps running'
sudo apt-get remove -y -qq mistel > /dev/null
for f in /usr/bin/mistel /usr/share/applications/Mistel.desktop /usr/share/mime/packages/mistel.xml /usr/lib/Mistel; do
  check "[ ! -e $f ]" "$f is gone"
done
check '[ "$(type_of "$demo/lumen-drift.mncf")" != application/x-mncf ]' 'the file type is gone'

appimage=$(ls "$folder"/*.AppImage)
chmod +x "$appimage"
export APPIMAGE_EXTRACT_AND_RUN=1
check "runs '$appimage'" 'the AppImage starts with a cheat file and keeps running'

echo 'install-check: the .deb installs, opens a cheat file and goes away cleanly, and the AppImage starts'
