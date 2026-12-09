#!/usr/bin/env bash
# Build a portable AppImage with the daemon, the GUI and the extractor tools.
#
# Requirements:
#   - cargo / rustc
#   - appimagetool (AUR: appimagetool-bin, or GitHub releases)
#   - system cabextract and 7zip (for firmware extraction at runtime)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
OUT="$ROOT/dist"
APPDIR="$OUT/AppDir"

APPIMAGETOOL="${APPIMAGETOOL:-appimagetool}"
if ! command -v "$APPIMAGETOOL" >/dev/null 2>&1; then
    echo "appimagetool no está instalado." >&2
    echo "  Arch: yay -S appimagetool-bin" >&2
    echo "  Otro: https://github.com/AppImage/appimagetool/releases" >&2
    exit 1
fi
for tool in cabextract 7z; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "Falta $tool; el AppImage lo necesita para extraer el firmware." >&2
        exit 1
    fi
done

cargo build --release -p kinectd -p kinectd-gui

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" \
         "$APPDIR/usr/lib/7zip" \
         "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
         "$APPDIR/usr/share/licenses/kinectd"

install -m 0755 "$ROOT/target/release/kinectd" "$APPDIR/usr/bin/kinectd"
install -m 0755 "$ROOT/target/release/kinectd-gui" "$APPDIR/usr/bin/kinectd-gui"
install -m 0755 "$ROOT/packaging/AppRun" "$APPDIR/AppRun"
install -m 0644 "$ROOT/packaging/kinectd.desktop" \
    "$APPDIR/usr/share/applications/kinectd.desktop"
install -m 0644 "$ROOT/packaging/kinectd.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps/kinectd.svg"

# Dynamic libraries that are not guaranteed on every distro.
for lib in libfreenect.so.0 libfreenect_sync.so.0 libusb-1.0.so.0; do
    src="$(ldconfig -p | awk -v name="$lib" '$1 == name && found == "" { found = $NF } END { if (found != "") print found }')"
    if [ -n "$src" ]; then
        cp -L "$src" "$APPDIR/usr/lib/$lib"
    else
        echo "No encontré $lib; el AppImage puede fallar." >&2
    fi
done

# Firmware extractor tools.
install -m 0755 "$(command -v cabextract)" "$APPDIR/usr/bin/cabextract"
cp -L /usr/lib/7zip/7z "$APPDIR/usr/lib/7zip/7z"
cp -L /usr/lib/7zip/7z.so "$APPDIR/usr/lib/7zip/7z.so"
cat > "$APPDIR/usr/bin/7z" <<'EOF'
#!/bin/sh
DIR="$(dirname "$(readlink -f "$0")")/../lib/7zip"
exec "$DIR/7z" "$@"
EOF
chmod 0755 "$APPDIR/usr/bin/7z"

cp "$APPDIR/usr/share/applications/kinectd.desktop" "$APPDIR/kinectd.desktop"
cp "$APPDIR/usr/share/icons/hicolor/scalable/apps/kinectd.svg" "$APPDIR/kinectd.svg"

cat > "$APPDIR/usr/share/licenses/kinectd/README" <<'EOF'
kinectd no incluye firmware de Microsoft.

El AppImage incluye cabextract (GPLv2) y 7-Zip (LGPL) para extraer
UACFirmware del instalador oficial de KinectRuntime. El firmware se
descarga a pedido del usuario y se cachea localmente; no se redistribuye.
EOF

mkdir -p "$OUT"
"$APPIMAGETOOL" "$APPDIR" "$OUT/kinectd-${VERSION}-x86_64.AppImage"
echo "Listo: $OUT/kinectd-${VERSION}-x86_64.AppImage"
