#!/bin/sh
# install-check.sh <folder>: installs the native GPUI .deb in <folder>, verifies file types,
# single-instance .mncf handoff in Xvfb/lavapipe, and clean removal.
set -eu

if [ -z "${MISTEL_CHECK_INSIDE:-}" ]; then
  sudo apt-get install -y -qq desktop-file-utils xvfb dbus mesa-vulkan-drivers > /dev/null
  MISTEL_CHECK_INSIDE=1 exec xvfb-run -a dbus-run-session -- sh "$0" "$@"
fi
export LIBGL_ALWAYS_SOFTWARE=1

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

data_dir="${XDG_DATA_HOME:-$HOME/.local/share}/io.github.davdxpx.mistel"
tabs_file="$data_dir/open_tabs.json"
tab() {
  i=0
  while [ $i -lt 45 ]; do
    if [ -f "$tabs_file" ] && grep -Fq "$1" "$tabs_file"; then return 0; fi
    sleep 1
    i=$((i + 1))
  done
  return 1
}

opens() {
  id=$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')
  cheat "lumen-drift-$id.mncf"
  cheat "night-tide-$id.mncf"
  "$1" "$demo/lumen-drift-$id.mncf" > "$demo/app.log" 2>&1 &
  pid=$!
  check "tab lumen-drift-$id.mncf" "$2 starts with a cheat file and records it in open_tabs.json"
  check "timeout 30 '$1' '$demo/night-tide-$id.mncf' >> '$demo/app.log' 2>&1" \
    'second launch hands its file to the open window and ends'
  check "tab night-tide-$id.mncf" 'second file is recorded in open_tabs.json'
  check "kill -0 $pid" "$2 is still running"
  kill "$pid"
  wait "$pid" || true
}

sudo apt-get install -y -qq "$folder"/*.deb > /dev/null
check '[ -x /usr/bin/mistel-app ]' '/usr/bin/mistel-app is installed'
check '[ -x /usr/bin/mistel ]' '/usr/bin/mistel CLI is installed'
check 'grep -q "^Exec=mistel-app %F" /usr/share/applications/Mistel.desktop' 'desktop entry passes files to mistel-app'
check '[ "$(type_of "$demo/lumen-drift.mncf")" = application/x-mncf ]' '.mncf files map to application/x-mncf'
check 'gio mime application/x-mncf | tee /dev/stderr | grep -q Mistel.desktop' 'Mistel opens application/x-mncf'
check 'gio mime application/x-mncp | grep -q Mistel.desktop' 'Mistel opens application/x-mncp'
check 'gio mime application/x-pnk | grep -q Mistel.desktop' 'Mistel opens application/x-pnk'
opens /usr/bin/mistel-app 'installed mistel-app'
sudo apt-get remove -y -qq mistel > /dev/null
for f in /usr/bin/mistel-app /usr/bin/mistel /usr/share/applications/Mistel.desktop /usr/share/mime/packages/mistel.xml; do
  check "[ ! -e $f ]" "$f is gone"
done

echo 'install-check: native .deb installs, handles single-instance files, and uninstalls cleanly'
