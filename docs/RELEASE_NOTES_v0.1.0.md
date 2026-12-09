# kinectd v0.1.0

Primer release de **kinectd**, la reescritura en Rust de Kinect for Linux para Kinect v1.

## Incluye

- Cámara **RGB 640×480@30**, **IR** y **depth** por libfreenect async.
- **Cámara virtual MJPEG 640×480@30** por v4l2loopback; compatible con Discord Phoenix, Chrome y Firefox.
- **Preview de la GUI por socket local**, sin ocupar `/dev/video10`.
- **Calidad de imagen** Bayer→RGB con VNG/PPG/bilinear y selección automática según el CPU.
- **Micrófono UAC** nativo por PipeWire (probado a 48 kHz).
- **Motor y LED** por `02bb` IF0/IF1 (tilt 5°→0° y LED verde/rojo/verde probados).
- **Firmware**: valida header/versión/SHA-256, sube el UAC y espera `02bb`; si falta, descarga/extrae el KinectRuntime oficial.
- **AppImage** x86-64 con daemon, GUI, libfreenect/libusb y herramientas de extracción.
- **Entrada de menú `.desktop`** + instalador para KDE/GNOME.

## Probado

- Kinect for Windows v1 **1473** sobre Arch Linux.
- **Discord Phoenix**: backend PipeWire, `chosen=640x480@30 Mjpeg`, primer frame OK.
- **Chrome** y **Firefox 161**: `getUserMedia` a 640×480 con la GUI abierta.
- **Micrófono**: captura 48 kHz estéreo, niveles presentes.
- **Motor/LED**: tilt y LED sin cortar cámara ni audio; `02bb` sigue presente.
- **30 fps** estables con la cámara virtual MJPEG.

## Descargar

- `kinectd-0.1.0-x86_64.AppImage`
- `SHA256SUMS`
- `install-desktop.sh` (launcher de menú)
- `kinectd.desktop` (entrada de referencia)
- `kinectd.svg` (icono)

Verificá el AppImage:

```bash
sha256sum -c SHA256SUMS
chmod +x kinectd-0.1.0-x86_64.AppImage
./kinectd-0.1.0-x86_64.AppImage
```

### Menú de aplicaciones

Descargá `install-desktop.sh`, `kinectd.desktop` y `kinectd.svg` en la misma carpeta que el AppImage y ejecutá:

```bash
chmod +x install-desktop.sh
./install-desktop.sh kinectd-0.1.0-x86_64.AppImage
```

El instalador crea `~/.local/share/applications/kinectd.desktop`, instala el icono y refresca el menú. Si movés el AppImage, volvé a ejecutarlo con la ruta nueva.

## Requisitos

- Linux x86-64, PipeWire, `v4l2loopback` con `exclusive_caps=1`.
- Acceso USB al Kinect mediante udev (`uaccess` recomendado; ver README).
- El firmware UAC de Microsoft **no** se incluye: se descarga desde el instalador oficial y se cachea localmente.

## Limitaciones conocidas

- `v4l2loopback` permite **un solo lector que haga streaming** a la vez. La GUI ya no compite; si Discord está usando la cámara, Chrome/Firefox no pueden abrirla en simultáneo.
- La cámara virtual entrega **MJPEG**; todavía no hay fallback YUYV para apps que no lo acepten.
- Falta probar el **cold boot** completo en un sistema limpio y en otra distro.
- El instalador systemd/udev y el nombre estable `/dev/kinect-camera` siguen pendientes.
- El modelo 1414 y el skeleton tracking del proyecto original no están verificados/portados.

## Migración

Este proyecto es la reescritura de [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux). El repo original sigue disponible; ver [docs/MIGRACION.md](https://github.com/RexxColder/kinectd/blob/main/docs/MIGRACION.md).

## Licencia

Código: MIT OR Apache-2.0. El AppImage incluye componentes GPL/LGPL (libfreenect, cabextract, 7-Zip); ver [THIRD_PARTY.md](https://github.com/RexxColder/kinectd/blob/main/THIRD_PARTY.md). El firmware de Microsoft no se redistribuye.
