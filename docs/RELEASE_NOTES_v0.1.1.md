# kinectd v0.1.1 — instalación desde cero, icono y selector de archivos

Release de corrección sobre v0.1.0 para que **kinectd funcione fresco en una instalación nueva**.

## Novedades

- **Instalador completo `packaging/install.sh`** (Arch / Debian-Ubuntu / Fedora):
  - dependencias del sistema, headers del kernel en ejecución y `v4l2loopback-dkms`;
  - `libfreenect` desde AUR en Arch (ya no está en core/extra), compilado desde GitHub en Debian/Ubuntu;
  - reglas udev `uaccess` + `GROUP=video` (sin `MODE=0666`), `/etc/modules-load.d/kinectd.conf` para cargar el loopback en cada arranque y ACL inmediata para Kinect ya conectados;
  - añade al usuario al grupo `video` e instala icono + entrada de menú.
- **Icono nuevo de la app**: `kinectd.svg` + PNG 256×256 y 128×128, embebido en la ventana nativa e instalado en `~/.local/share/icons/hicolor/`.
- **Selector de archivos nativo**: el botón **Archivo local** abre un diálogo (`rfd` → xdg-desktop-portal, fallback `zenity`) para elegir un `KinectRuntime-v1.8-Setup.exe` o un UAC `.bin` ya descargado; valida SHA-256/header, lo cachea y lo sube sin depender de la descarga automática.
- **`AppRun` y daemon más robustos**: intenta cargar `v4l2loopback` con `sudo -n`/`pkexec`, avisa con claridad si falta `/dev/video10` en vez de fallar con `NotFound`, y no arranca un daemon sin cámara virtual.
- **`build-appimage.sh` portable**: descarga `appimagetool` automáticamente si no está, encuentra `7z`/`7z.so` de Arch o Debian y hace build atómico (se puede reconstruir con el AppImage anterior montado).
- Mensajes de error claros, tests de GUI/firmware y README actualizado.

## Descargar

- **`kinectd-0.1.1-linux-x86_64.tar.gz`** (recomendado): AppImage + carpeta `packaging/` completa.
- `kinectd-0.1.1-x86_64.AppImage` (binario suelto).
- `install.sh`, `install-desktop.sh`, `kinectd.desktop`, `kinectd.svg`, `kinectd.png`, `kinectd-128.png`.
- `SHA256SUMS`.

```bash
# Instalación completa desde cero
tar -xzf kinectd-0.1.1-linux-x86_64.tar.gz
./packaging/install.sh

# O solo el AppImage (si ya tenés v4l2loopback y udev configurados)
sha256sum -c SHA256SUMS
chmod +x kinectd-0.1.1-x86_64.AppImage
./kinectd-0.1.1-x86_64.AppImage
```

Si descargás únicamente `install.sh`, baja el bundle v0.1.1 automáticamente a `~/.cache/kinectd/`.

## Verificado

- `cargo test --workspace`: 7/7 OK.
- `install.sh` + `build-appimage.sh` sobre Arch Linux (kernel `7.3.11-zen1-2-zen`).
- Kinect for Windows v1 **1473**: daemon en `/dev/video10`, preview conectado, `status → ok auto sharp`, ~25-30 fps, `errors=0`, sin errores de permisos USB.
- Selector nativo: backend `xdg-desktop-portal` respondiendo en Wayland/KDE, con fallback `zenity`.

## Requisitos y limitaciones

- Linux x86-64, PipeWire, USB 2.0, `v4l2loopback` con `exclusive_caps=1`.
- Si usás **Secure Boot**, los módulos DKMS hay que firmarlos para que carguen.
- El firmware UAC de Microsoft **no** se incluye: se descarga desde el instalador oficial (o se elige por el selector) y se cachea localmente.
- `v4l2loopback` permite **un solo lector que haga streaming** a la vez; la GUI no compite por `/dev/video10`.
- La cámara virtual entrega **MJPEG**; sin fallback YUYV. Falta validar cold boot completo y el modelo 1414.

## Migración y licencia

Sucesor de [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux); ver [docs/MIGRACION.md](https://github.com/RexxColder/kinectd/blob/main/docs/MIGRACION.md).
Código: MIT OR Apache-2.0. El AppImage incluye libfreenect (GPL-2.0+), cabextract (GPL-2.0+) y 7-Zip (LGPL-2.1+); ver [THIRD_PARTY.md](https://github.com/RexxColder/kinectd/blob/main/THIRD_PARTY.md). El firmware de Microsoft no se redistribuye.
