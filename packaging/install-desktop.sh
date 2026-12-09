#!/usr/bin/env bash
# Instala un launcher de menú para el AppImage de kinectd.
#
# Uso:
#   ./install-desktop.sh [/ruta/kinectd-0.1.0-x86_64.AppImage]
#
# Crea ~/.local/share/applications/kinectd.desktop, instala el icono y apunta
# el Exec al AppImage indicado. No copia el AppImage: si lo movés, volvé a
# ejecutar este script con la ruta nueva.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
APPIMAGE="${1:-$ROOT/dist/kinectd-0.1.0-x86_64.AppImage}"

if [ ! -f "$APPIMAGE" ]; then
    echo "No encuentro el AppImage: $APPIMAGE" >&2
    echo "Uso: $0 [/ruta/kinectd-0.1.0-x86_64.AppImage]" >&2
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
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"
DESKTOP="$DESKTOP_DIR/kinectd.desktop"
ICON="$ICON_DIR/kinectd.svg"

mkdir -p "$DESKTOP_DIR" "$ICON_DIR"
install -m 0644 "$ICON_SRC" "$ICON"

cat > "$DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=kinectd
GenericName=Kinect Camera
Comment=Kinect v1 camera, virtual camera, microphone, motor and LED
Exec="$APPIMAGE"
TryExec=$APPIMAGE
Icon=$ICON
Terminal=false
Categories=AudioVideo;Video;
Keywords=kinect;camera;webcam;virtual camera;microphone;motor;LED;
StartupNotify=true
StartupWMClass=kinectd
EOF
chmod 0644 "$DESKTOP"

update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 >/dev/null 2>&1 || true
fi

echo "Instalado: $DESKTOP"
echo "AppImage:  $APPIMAGE"
echo "Icono:     $ICON"
