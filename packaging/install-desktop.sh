#!/usr/bin/env bash
# Instala un launcher de menú para el AppImage de kinectd.
#
# Uso:
#   ./install-desktop.sh [/ruta/kinectd-0.1.3-x86_64.AppImage]
#
# Crea ~/.local/share/applications/kinectd.desktop, instala el icono y apunta
# el Exec al AppImage indicado. No copia el AppImage: si lo movés, volvé a
# ejecutar este script con la ruta nueva.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
APPIMAGE="${1:-$ROOT/dist/kinectd-0.1.3-x86_64.AppImage}"

if [ "${1:-}" = "--full" ]; then
    shift
    exec bash "$SCRIPT_DIR/install.sh" "${1:-$ROOT/dist/kinectd-0.1.3-x86_64.AppImage}"
fi

if [ ! -f "$APPIMAGE" ]; then
    echo "No encuentro el AppImage: $APPIMAGE" >&2
    echo "Uso: $0 [/ruta/kinectd-0.1.3-x86_64.AppImage]" >&2
    exit 1
fi
if [ ! -x "$APPIMAGE" ]; then
    echo "El AppImage no es ejecutable: $APPIMAGE" >&2
    echo "Ejecutá: chmod +x \"$APPIMAGE\"" >&2
    exit 1
fi
APPIMAGE="$(readlink -f "$APPIMAGE")"

ICON_SRC="$SCRIPT_DIR/kinectd.svg"
if [ ! -f "$ICON_SRC" ]; then
    ICON_SRC="$ROOT/packaging/kinectd.svg"
fi
if [ ! -f "$ICON_SRC" ]; then
    echo "No encuentro kinectd.svg junto al instalador ni en packaging/." >&2
    exit 1
fi

DESKTOP_DIR="$HOME/.local/share/applications"
ICON_BASE="$HOME/.local/share/icons/hicolor"
DESKTOP="$DESKTOP_DIR/kinectd.desktop"

mkdir -p "$DESKTOP_DIR" \
         "$ICON_BASE/scalable/apps" \
         "$ICON_BASE/256x256/apps" \
         "$ICON_BASE/128x128/apps"
install -m 0644 "$ICON_SRC" "$ICON_BASE/scalable/apps/kinectd.svg"
if [ -f "$SCRIPT_DIR/kinectd.png" ]; then
    install -m 0644 "$SCRIPT_DIR/kinectd.png" "$ICON_BASE/256x256/apps/kinectd.png"
fi
if [ -f "$SCRIPT_DIR/kinectd-128.png" ]; then
    install -m 0644 "$SCRIPT_DIR/kinectd-128.png" "$ICON_BASE/128x128/apps/kinectd.png"
fi

cat > "$DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=kinectd
GenericName=Kinect Camera
Comment=Kinect v1 camera, virtual camera, microphone, motor and LED
Exec="$APPIMAGE"
TryExec=$APPIMAGE
Icon=kinectd
Terminal=false
Categories=AudioVideo;Video;
Keywords=kinect;camera;webcam;virtual camera;microphone;motor;LED;
StartupNotify=true
StartupWMClass=kinectd
EOF
chmod 0644 "$DESKTOP"

update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
gtk-update-icon-cache -f -t "$ICON_BASE" >/dev/null 2>&1 || true
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 >/dev/null 2>&1 || true
fi

echo "Instalado: $DESKTOP"
echo "AppImage:  $APPIMAGE"
echo "Iconos:    $ICON_BASE/{scalable,256x256,128x128}/apps/kinectd.*"
