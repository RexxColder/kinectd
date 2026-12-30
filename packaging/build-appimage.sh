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

if [ -z "${APPIMAGETOOL:-}" ] && command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL="appimagetool"
fi
if [ -z "${APPIMAGETOOL:-}" ] || ! command -v "$APPIMAGETOOL" >/dev/null 2>&1; then
    TOOL_DIR="$HOME/.cache/kinectd/tools"
    mkdir -p "$TOOL_DIR"
    if [ ! -x "$TOOL_DIR/appimagetool.AppImage" ]; then
        echo "Descargando appimagetool a $TOOL_DIR…"
        curl -fL --max-time 180 \
            https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage \
            -o "$TOOL_DIR/appimagetool.AppImage"
        chmod +x "$TOOL_DIR/appimagetool.AppImage"
    fi
    APPIMAGETOOL="$TOOL_DIR/appimagetool.AppImage"
fi
for tool in cabextract 7z; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "Falta $tool; el AppImage lo necesita para extraer el firmware." >&2
        exit 1
    fi
done

cargo build --release -p kinectd -p kinectd-gui
cargo build --release -p kinectd-firmware --bin kinectd-firmware-autoload

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" \
         "$APPDIR/usr/lib/7zip" \
         "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
         "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
         "$APPDIR/usr/share/icons/hicolor/128x128/apps" \
         "$APPDIR/usr/share/licenses/kinectd"

install -m 0755 "$ROOT/target/release/kinectd" "$APPDIR/usr/bin/kinectd"
install -m 0755 "$ROOT/target/release/kinectd-gui" "$APPDIR/usr/bin/kinectd-gui"
install -m 0755 "$ROOT/target/release/kinectd-firmware-autoload" "$APPDIR/usr/bin/kinectd-firmware-autoload"
install -m 0755 "$ROOT/packaging/AppRun" "$APPDIR/AppRun"
install -m 0644 "$ROOT/packaging/kinectd.desktop" \
    "$APPDIR/usr/share/applications/kinectd.desktop"
install -m 0644 "$ROOT/packaging/kinectd.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps/kinectd.svg"
install -m 0644 "$ROOT/packaging/kinectd.png" \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps/kinectd.png"
install -m 0644 "$ROOT/packaging/kinectd-128.png" \
    "$APPDIR/usr/share/icons/hicolor/128x128/apps/kinectd.png"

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
if [ -f /usr/lib/7zip/7z ]; then
    SEVENZ_BIN=/usr/lib/7zip/7z
elif [ -f /usr/lib/p7zip/7z ]; then
    SEVENZ_BIN=/usr/lib/p7zip/7z
else
    SEVENZ_BIN="$(readlink -f "$(command -v 7z)")"
fi
SEVENZ_DIR="$(dirname "$SEVENZ_BIN")"
install -m 0755 "$SEVENZ_BIN" "$APPDIR/usr/lib/7zip/7z.real"
if [ -f "$SEVENZ_DIR/7z.so" ]; then
    cp -L "$SEVENZ_DIR/7z.so" "$APPDIR/usr/lib/7zip/7z.so"
else
    SEVENZ_SO="$(ldd "$SEVENZ_BIN" | awk '/7z\.so/ { print $3; exit }')"
    if [ -n "$SEVENZ_SO" ] && [ -f "$SEVENZ_SO" ]; then
        cp -L "$SEVENZ_SO" "$APPDIR/usr/lib/7zip/7z.so"
    else
        echo "No encontré 7z.so; la extracción de firmware puede fallar." >&2
    fi
fi
cat > "$APPDIR/usr/bin/7z" <<'EOF'
#!/bin/sh
DIR="$(dirname "$(readlink -f "$0")")/../lib/7zip"
exec "$DIR/7z.real" "$@"
EOF
chmod 0755 "$APPDIR/usr/bin/7z"

cp "$APPDIR/usr/share/applications/kinectd.desktop" "$APPDIR/kinectd.desktop"
cp "$APPDIR/usr/share/icons/hicolor/scalable/apps/kinectd.svg" "$APPDIR/kinectd.svg"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/kinectd.png" "$APPDIR/kinectd.png"

cat > "$APPDIR/usr/share/licenses/kinectd/README" <<'EOF'
kinectd no incluye firmware de Microsoft.

El AppImage incluye cabextract (GPLv2) y 7-Zip (LGPL) para extraer
UACFirmware del instalador oficial de KinectRuntime. El firmware se
descarga a pedido del usuario y se cachea localmente; no se redistribuye.
EOF

mkdir -p "$OUT"
OUT_FILE="$OUT/kinectd-${VERSION}-x86_64.AppImage"
TMP_FILE="$OUT/.kinectd-${VERSION}-x86_64.AppImage.tmp"
rm -f "$TMP_FILE"
# Generar en temporal y reemplazar con mv: permite reconstruir aunque el
# AppImage anterior esté montado en FUSE ("Text file busy").
"$APPIMAGETOOL" "$APPDIR" "$TMP_FILE"
chmod +x "$TMP_FILE"
mv -f "$TMP_FILE" "$OUT_FILE"
echo "Listo: $OUT_FILE"
