#!/bin/sh
# build-deb.sh <version> <bin-dir> <out-dir>: packages mistel-app and mistel CLI into Mistel_<version>_amd64.deb.
set -eu

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <version> <bin-dir> <out-dir>" >&2
  exit 2
fi

ver="$1"
bin_dir="$2"
out_dir="$3"
here=$(cd "$(dirname "$0")" && pwd)
repo_root=$(cd "$here/../../.." && pwd)

pkg="Mistel_${ver}_amd64.deb"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage/DEBIAN" \
  "$stage/usr/bin" \
  "$stage/usr/share/applications" \
  "$stage/usr/share/mime/packages" \
  "$stage/usr/share/icons/hicolor/scalable/apps"

install -m 755 "$bin_dir/mistel-app" "$stage/usr/bin/mistel-app"
install -m 755 "$bin_dir/mistel" "$stage/usr/bin/mistel"
install -m 644 "$here/Mistel.desktop" "$stage/usr/share/applications/Mistel.desktop"
install -m 644 "$here/mistel.xml" "$stage/usr/share/mime/packages/mistel.xml"
install -m 644 "$repo_root/app/packaging/icons/mistel-icon.svg" \
  "$stage/usr/share/icons/hicolor/scalable/apps/mistel.svg"

cat > "$stage/DEBIAN/control" <<EOF
Package: mistel
Version: $ver
Section: devel
Priority: optional
Architecture: amd64
Maintainer: David <217132185+davdxpx@users.noreply.github.com>
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libfontconfig1, libvulkan1
Description: Native GPUI desktop workbench and CLI for Mistel
 Mistel provides a native desktop workbench (mistel-app) and CLI/MCP server (mistel)
 for cheat authoring (.mncf), kit packaging (.mncp/.pnk), and recompilation workflows.
EOF

cat > "$stage/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
EOF
chmod 755 "$stage/DEBIAN/postinst"

cat > "$stage/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
EOF
chmod 755 "$stage/DEBIAN/postrm"

mkdir -p "$out_dir"
dpkg-deb --build --root-owner-group "$stage" "$out_dir/$pkg"
echo "Built $out_dir/$pkg"
