#!/usr/bin/env bash
# Instalación completa de kinectd desde un sistema recién instalado.
#
# Uso:
#   ./packaging/install.sh [/ruta/kinectd-0.1.3-x86_64.AppImage]
#
# Si se descarga install.sh suelto desde el release, baja automáticamente el
# bundle con el resto de los archivos de packaging y el AppImage.
#
# Hace todo lo que el AppImage no puede hacer sin root:
#   1. Dependencias del sistema (v4l2loopback-dkms + headers del kernel,
#      libfreenect, cabextract, 7z, zenity para el selector de archivos).
#   2. Reglas udev uaccess/GROUP=video y configuración del módulo v4l2loopback.
#   3. Carga el módulo y verifica /dev/video10.
#   4. Instala el cargador automático de UAC (udev) y el servicio systemd de
#      usuario para que el daemon quede abierto en cada init.
#   5. Instala el icono y la entrada de menú apuntando al AppImage.
set -euo pipefail

RELEASE_VERSION="0.1.3"
RELEASE_BASE="https://github.com/RexxColder/kinectd/releases/download/v${RELEASE_VERSION}"
FW_SHA256="4467ae36ad378c58477432729d74eed0f9d45d35213f4430a781d90f64cea3f9"
INSTALLER_SHA256="f4d4143fb0f0a8d276889c077bfc8af42bfe99c128cadab5e316bf015a9858e9"

say() { printf '\n==> %s\n' "$*"; }
warn() { printf 'AVISO: %s\n' "$*" >&2; }

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Si falta algún archivo de packaging (install.sh descargado solo), traemos
# el bundle del release a ~/.cache/kinectd y lo usamos como directorio base.
if [ ! -f "$SCRIPT_DIR/install-desktop.sh" ] || [ ! -f "$SCRIPT_DIR/udev/90-kinectd.rules" ] \
   || [ ! -f "$SCRIPT_DIR/udev/91-kinectd-autoload.rules" ] \
   || [ ! -f "$SCRIPT_DIR/systemd/kinectd.service" ] \
   || [ ! -f "$SCRIPT_DIR/modprobe.d/kinectd.conf" ] || [ ! -f "$SCRIPT_DIR/modules-load.d/kinectd.conf" ]; then
    BUNDLE_DIR="$HOME/.cache/kinectd/release-v${RELEASE_VERSION}"
    if [ ! -f "$BUNDLE_DIR/packaging/udev/90-kinectd.rules" ]; then
        say "Faltan archivos de packaging; descargando bundle v${RELEASE_VERSION}…"
        mkdir -p "$BUNDLE_DIR"
        curl -fL --max-time 180 \
            "${RELEASE_BASE}/kinectd-${RELEASE_VERSION}-linux-x86_64.tar.gz" \
            -o "$BUNDLE_DIR/bundle.tar.gz"
        tar -xzf "$BUNDLE_DIR/bundle.tar.gz" -C "$BUNDLE_DIR"
    fi
    SCRIPT_DIR="$BUNDLE_DIR/packaging"
fi

ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
APPIMAGE="${1:-$ROOT/dist/kinectd-${RELEASE_VERSION}-x86_64.AppImage}"
if [ ! -f "$APPIMAGE" ] && [ -f "$ROOT/kinectd-${RELEASE_VERSION}-x86_64.AppImage" ]; then
    APPIMAGE="$ROOT/kinectd-${RELEASE_VERSION}-x86_64.AppImage"
fi
if [ ! -f "$APPIMAGE" ]; then
    warn "No encuentro el AppImage: $APPIMAGE"
    warn "Pasá la ruta como primer argumento: ./packaging/install.sh /ruta/kinectd-${RELEASE_VERSION}-x86_64.AppImage"
    exit 1
fi

. /etc/os-release
DISTRO_ID="${ID:-}"
DISTRO_LIKE="${ID_LIKE:-}"

# Con pipefail, `grep -q` puede provocar SIGPIPE en el comando anterior;
# awk consume toda la entrada y evita falsos negativos.
has_lib() {
    ldconfig -p 2>/dev/null | awk -v name="$1" '$1 == name { found = 1 } END { exit !found }'
}
module_loaded() {
    lsmod 2>/dev/null | awk -v name="$1" '$1 == name { found = 1 } END { exit !found }'
}
sha256_of() {
    sha256sum "$1" 2>/dev/null | cut -d' ' -f1
}

say "Detectada distribución: $DISTRO_ID ($DISTRO_LIKE)"
SUDO="sudo"
[ "$(id -u)" -eq 0 ] && SUDO=""
TARGET_USER="${SUDO_USER:-$(id -un)}"
TARGET_HOME="$(getent passwd "$TARGET_USER" | cut -d: -f6)"
[ -n "$TARGET_HOME" ] || TARGET_HOME="$HOME"

AS_USER() {
    if [ "$(id -u)" -eq 0 ]; then
        runuser -u "$TARGET_USER" -- "$@"
    else
        sudo -u "$TARGET_USER" "$@"
    fi
}

kernel_headers_arch() {
    case "$(uname -r)" in
        *-zen*)      echo linux-zen-headers ;;
        *-lts*)      echo linux-lts-headers ;;
        *-hardened*) echo linux-hardened-headers ;;
        *)           echo linux-headers ;;
    esac
}

install_libfreenect_arch() {
    $SUDO ldconfig
    if has_lib 'libfreenect.so.0' || [ -e /usr/lib/libfreenect.so.0 ] || [ -e /usr/lib64/libfreenect.so.0 ]; then
        say "libfreenect ya está instalado"
        return
    fi
    say "Instalando libfreenect desde AUR (ya no está en core/extra)"
    if command -v yay >/dev/null 2>&1; then
        yay -S --needed --noconfirm libfreenect
    elif command -v paru >/dev/null 2>&1; then
        paru -S --needed --noconfirm libfreenect
    else
        local tmp
        tmp="$(mktemp -d)"
        (
            cd "$tmp"
            curl -fsSL https://aur.archlinux.org/cgit/aur.git/snapshot/libfreenect.tar.gz -o libfreenect.tar.gz
            tar -xzf libfreenect.tar.gz
            cd libfreenect
            makepkg -si --noconfirm
        )
        rm -rf "$tmp"
    fi
}

if [[ "$DISTRO_ID" == "arch" || "$DISTRO_LIKE" == *"arch"* ]]; then
    say "Instalando dependencias (Arch)"
    # v4l2loopback-dkms necesita los headers del kernel en ejecución para compilar el módulo.
    $SUDO pacman -S --noconfirm --needed \
        base-devel cmake clang pkgconf libusb \
        v4l2loopback-dkms "$(kernel_headers_arch)" \
        cabextract 7zip zenity
    install_libfreenect_arch
elif [[ "$DISTRO_ID" == "ubuntu" || "$DISTRO_ID" == "debian" || "$DISTRO_LIKE" == *"debian"* ]]; then
    say "Instalando dependencias (Debian/Ubuntu)"
    $SUDO apt-get update
    $SUDO apt-get install -y \
        build-essential cmake pkg-config libusb-1.0-0-dev \
        "linux-headers-$(uname -r)" v4l2loopback-dkms \
        cabextract p7zip-full zenity
    if ! has_lib 'libfreenect.so.0'; then
        tmp="$(mktemp -d)"
        git clone --depth 1 https://github.com/OpenKinect/libfreenect.git "$tmp/libfreenect"
        cmake -S "$tmp/libfreenect" -B "$tmp/build" -DCMAKE_INSTALL_PREFIX=/usr \
            -DBUILD_OPENNI2_DRIVER=OFF -DBUILD_PYTHON3=OFF -DBUILD_EXAMPLES=OFF
        cmake --build "$tmp/build" -j
        $SUDO cmake --install "$tmp/build"
        $SUDO ldconfig
        rm -rf "$tmp"
    fi
elif [[ "$DISTRO_ID" == "fedora" || "$DISTRO_LIKE" == *"fedora"* ]]; then
    say "Instalando dependencias (Fedora)"
    $SUDO dnf install -y \
        gcc gcc-c++ make cmake clang pkgconf-pkg-config libusb1-devel \
        "kernel-devel-$(uname -r)" v4l2loopback kmod-v4l2loopback \
        cabextract p7zip zenity
    if ! has_lib 'libfreenect.so.0'; then
        warn "Fedora no provee libfreenect en los repos estándar; compilalo desde https://github.com/OpenKinect/libfreenect"
    fi
else
    warn "Distro no reconocida; instalá manualmente v4l2loopback-dkms, headers del kernel, libfreenect, cabextract, 7z y zenity"
fi

say "Instalando reglas udev y configuración del loopback"
# Las reglas antiguas de libfreenect (MODE=0666) no deben mezclarse con uaccess.
$SUDO rm -f /etc/udev/rules.d/51-kinect.rules
$SUDO install -Dm644 "$SCRIPT_DIR/udev/90-kinectd.rules" /etc/udev/rules.d/90-kinectd.rules
$SUDO install -Dm644 "$SCRIPT_DIR/udev/91-kinectd-autoload.rules" /etc/udev/rules.d/91-kinectd-autoload.rules
$SUDO install -Dm644 "$SCRIPT_DIR/modprobe.d/kinectd.conf" /etc/modprobe.d/kinectd.conf
$SUDO install -Dm644 "$SCRIPT_DIR/modules-load.d/kinectd.conf" /etc/modules-load.d/kinectd.conf
$SUDO udevadm control --reload-rules || true
$SUDO udevadm trigger || true

# Además de uaccess, GROUP="video" en las reglas cubre cambios de modo USB
# (02ad -> 02bb) y sesiones sin logind.
if getent group video >/dev/null 2>&1; then
    if ! id -nG "$TARGET_USER" | awk '{ for (i = 1; i <= NF; i++) if ($i == "video") found = 1 } END { exit !found }'; then
        say "Añadiendo a $TARGET_USER al grupo video (surte efecto al cerrar sesión)"
        $SUDO usermod -aG video "$TARGET_USER" || warn "No pude añadir $TARGET_USER al grupo video"
    fi
fi

# logind aplica uaccess al conectar el dispositivo; si ya estaba enchufado
# antes de instalar las reglas, replicamos la ACL para que funcione sin replugar.
if command -v setfacl >/dev/null 2>&1; then
    for usb in /sys/bus/usb/devices/*; do
        [ -f "$usb/idVendor" ] || continue
        [ "$(cat "$usb/idVendor")" = "045e" ] || continue
        bus="$(cat "$usb/busnum")"
        dev="$(cat "$usb/devnum")"
        node="/dev/bus/usb/$(printf '%03d' "$bus")/$(printf '%03d' "$dev")"
        [ -e "$node" ] && $SUDO setfacl -m "u:${TARGET_USER}:rw" "$node" || true
    done
fi

if ! module_loaded v4l2loopback; then
    say "Cargando módulo v4l2loopback"
    $SUDO modprobe v4l2loopback || warn "No se pudo cargar v4l2loopback"
fi

if [ -e /dev/video10 ]; then
    say "Cámara virtual lista: /dev/video10"
    command -v v4l2-ctl >/dev/null 2>&1 && v4l2-ctl --list-devices || true
else
    warn "/dev/video10 no existe. Verificá que el módulo esté cargado:"
    warn "  sudo modprobe v4l2loopback && v4l2-ctl --list-devices"
fi

say "Instalando cargador automático del UAC y servicio de sesión (init)"
APP_DIR="$TARGET_HOME/.local/share/kinectd/app"
EXTRACT_DIR="$(mktemp -d)"
trap 'rm -rf "$EXTRACT_DIR"' EXIT
(cd "$EXTRACT_DIR" && "$APPIMAGE" --appimage-extract >/dev/null)

$SUDO install -m 0755 "$EXTRACT_DIR/squashfs-root/usr/bin/kinectd-firmware-autoload" \
    /usr/local/bin/kinectd-firmware-autoload

# El UAC se sube a RAM en cada init: instalarlo en /usr/lib/firmware permite
# que la regla udev (root) lo encuentre usando solo archivos ya cacheados.
SYS_FW="/usr/lib/firmware/kinect_uac_firmware.bin"
if [ "$(sha256_of "$SYS_FW")" != "$FW_SHA256" ]; then
    cached_uac="$TARGET_HOME/.local/share/kinectd/firmware/UAC-1.2.709.0.bin"
    installer="$TARGET_HOME/.cache/kinectd/KinectRuntime-v1.8-Setup.exe"
    found=""
    if [ "$(sha256_of "$cached_uac")" = "$FW_SHA256" ]; then
        found="$cached_uac"
    elif [ "$(sha256_of "$installer")" = "$INSTALLER_SHA256" ]; then
        say "Extrayendo UAC del KinectRuntime ya cacheado (sin descargar)…"
        tmp="$(mktemp -d)"
        cabextract -q -F 0 -F a2 -d "$tmp" "$installer" >/dev/null 2>&1 || true
        if [ -f "$tmp/a2" ]; then
            7z e -y "$tmp/a2" "-o$tmp" UACFirmware >/dev/null 2>&1 || true
        fi
        if [ "$(sha256_of "$tmp/UACFirmware")" = "$FW_SHA256" ]; then
            found="$tmp/UACFirmware"
            cp -f "$found" "$EXTRACT_DIR/uac.bin"
            found="$EXTRACT_DIR/uac.bin"
        fi
        rm -rf "$tmp"
    fi
    if [ -n "$found" ]; then
        $SUDO install -Dm644 "$found" "$SYS_FW"
        say "UAC cacheado instalado en $SYS_FW"
    else
        warn "No hay UAC cacheado todavía: la primera descarga se hará al abrir kinectd y aceptar el aviso."
    fi
fi

mkdir -p "$TARGET_HOME/.config/systemd/user"
install -m 0644 "$SCRIPT_DIR/systemd/kinectd.service" "$TARGET_HOME/.config/systemd/user/kinectd.service"
[ "$(id -u)" -eq 0 ] && chown -R "$TARGET_USER:$(id -gn "$TARGET_USER")" "$TARGET_HOME/.config/systemd"

# Extraemos la AppDir en una ruta estable (sin FUSE) para que systemd pueda
# ejecutar el daemon aunque el usuario cierre la GUI.
rm -rf "$APP_DIR"
mkdir -p "$(dirname "$APP_DIR")"
cp -a "$EXTRACT_DIR/squashfs-root" "$APP_DIR"

service_env=""
if [ -d "/run/user/$(id -u "$TARGET_USER")" ]; then
    service_env="XDG_RUNTIME_DIR=/run/user/$(id -u "$TARGET_USER") DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u "$TARGET_USER")/bus"
fi
if [ -n "$service_env" ] && AS_USER env $service_env systemctl --user daemon-reload 2>/dev/null; then
    # Si ya estaba corriendo una versión anterior, recargamos para aplicar el
    # nuevo ExecStart/ExecStartPre sin esperar al próximo inicio de sesión.
    if AS_USER env $service_env systemctl --user is-active --quiet kinectd.service; then
        AS_USER env $service_env systemctl --user restart kinectd.service || \
            warn "No se pudo reiniciar kinectd.service."
    else
        AS_USER env $service_env systemctl --user enable --now kinectd.service || \
            warn "No se pudo activar kinectd.service; se iniciará al entrar a la sesión."
    fi
else
    say "Servicio instalado; se activará automáticamente en el próximo inicio de sesión."
fi

# Si el Kinect está en bootloader (02ad), subimos el UAC cacheado ahora mismo.
FW_LOG="/var/log/kinectd-firmware.log"
if [ ! -w "$FW_LOG" ]; then
    FW_LOG="$TARGET_HOME/.cache/kinectd/kinectd-firmware.log"
    mkdir -p "$(dirname "$FW_LOG")"
fi
/usr/local/bin/kinectd-firmware-autoload >>"$FW_LOG" 2>&1 || true

say "Instalando icono y entrada de menú"
bash "$SCRIPT_DIR/install-desktop.sh" "$APPIMAGE"

say "Listo. Abrí kinectd desde el menú o ejecutá: \"$APPIMAGE\""
