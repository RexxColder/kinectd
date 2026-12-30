# kinectd

**Kinect v1 for Linux, reescrito en Rust.** Cámara RGB/IR/depth, cámara virtual, micrófono, motor/LED y firmware — sin root, sin SHM y sin Qt/OpenCV/OpenNI2.

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#licencia)
[![Platform](https://img.shields.io/badge/platform-Linux-lightgrey.svg)](#requisitos)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](#compilar-y-correr-desde-el-código)

![Captura de kinectd](docs/screenshot.png)

`kinectd` es la reescritura de [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux), el proyecto original en C++/Qt6 con daemon root, SHM y driver OpenNI2. El original sigue disponible y este repo es su sucesor limpio, pensado para ser más chico, seguro y fácil de empaquetar. Ver [Migración](docs/MIGRACION.md).

## Estado

Funciona en un **Kinect for Windows v1 (1473)** sobre **Arch Linux**:

- Cámara **RGB 640×480@30**, **IR** y **depth** por libfreenect async.
- **Cámara virtual MJPEG 640×480@30** por v4l2loopback (`/dev/video10`), compatible con Discord, Chrome y Firefox.
- **GUI sin ocupar la cámara**: el preview llega por `$XDG_RUNTIME_DIR/kinectd/preview.sock` (0600).
- **Micrófono UAC** nativo por PipeWire después de cargar el firmware (probado a 48 kHz).
- **Motor y LED** por `02bb` IF0/IF1, sin desbindear `snd-usb-audio` (tilt y LED probados).
- **Firmware**: valida header/versión/SHA-256, sube el UAC y espera `02bb`; una vez cacheado se reenvía solo en cada init/reconexión (sin popup ni descarga), y si falta ofrece descargar/extraer el instalador oficial de Microsoft.
- **Calidad de imagen**: Bayer→RGB con VNG/PPG/bilinear y selección automática según el CPU.
- **AppImage** de ~7,1 MB con daemon, GUI y herramientas de extracción.

Pendiente:

1. Nombre estable `/dev/kinect-camera`.
2. Probar el cold boot completo (desenchufar/enchufar, `02ad` → subida → `02bb`) en otra máquina.
3. Probar en otras distros y en el modelo 1414.
4. Skeleton tracking del proyecto original: **no** está portado.

## Requisitos

- **Hardware:** Kinect for Windows v1 **1473** (probado) o Xbox 360 Kinect 1414 (cámara/audio; el motor puede requerir otro firmware).
- **Sistema:** Linux x86-64, USB 2.0, PipeWire.
- **Kernel:** `v4l2loopback` (DKMS + headers del kernel en ejecución) para la cámara virtual `/dev/video10`.
- **Permisos:** reglas udev `uaccess` para acceder al Kinect sin root (ver abajo).
- **Para compilar:** Rust 1.85+, `clang`/`libclang` (bindgen de v4l2), `libfreenect`/`libusb` (headers y libs), `cabextract` y `7z` si vas a generar el AppImage.
- **Selector de archivos:** `xdg-desktop-portal` o `zenity` para el diálogo nativo de «Archivo local».
- **AppImage:** `build-appimage.sh` descarga `appimagetool` automáticamente si no está; el AppImage ya incluye `libfreenect`, `libusb`, `cabextract` y `7z`.

## Descargar / instalar

El [release](https://github.com/RexxColder/kinectd/releases/latest) incluye el AppImage para x86-64:

```bash
chmod +x kinectd-0.1.3-x86_64.AppImage
./kinectd-0.1.3-x86_64.AppImage
```

**Instalación desde cero (recomendada):** descargá el bundle
`kinectd-0.1.3-linux-x86_64.tar.gz` (trae el AppImage y todo `packaging/`), extraelo y ejecutá
`packaging/install.sh`. En una instalación nueva de Arch/Debian/Fedora instala las dependencias
del sistema (incluye `libfreenect` desde AUR en Arch, ya que salió de los repos oficiales),
los headers del kernel y `v4l2loopback-dkms`, las reglas udev (`uaccess` + `GROUP=video`),
la configuración de modprobe y `modules-load.d` para que `/dev/video10` exista también después
de reiniciar, carga el módulo y aplica las ACL a los Kinect ya conectados. También instala el
**cargador automático de UAC** (`kinectd-firmware-autoload` + regla udev sobre `02ad`),
el **servicio systemd de usuario** (`kinectd.service`, para que el daemon quede abierto
al iniciar la sesión y al cerrar la GUI), y el **icono** (SVG + PNG) y la entrada del menú:

```bash
tar -xzf kinectd-0.1.3-linux-x86_64.tar.gz
./packaging/install.sh
```

Si descargás `install.sh` suelto del release, él mismo baja el bundle y usa sus archivos.

Si ya corrés el AppImage sin haber instalado el sistema, `AppRun` intenta cargar
`v4l2loopback` con `sudo -n modprobe` (o `pkexec` si hay polkit) y muestra un aviso claro
si `/dev/video10` no existe.

También se puede generar localmente:

```bash
git clone https://github.com/RexxColder/kinectd.git
cd kinectd
./packaging/build-appimage.sh
./dist/kinectd-0.1.3-x86_64.AppImage
```

El `AppRun` levanta el daemon solo si no está activo `kinectd.service`; si el servicio gestiona la sesión, cerrar la GUI **no** mata el daemon. Los logs del daemon quedan en `~/.cache/kinectd/kinectd-appimage.log` y los de la carga de UAC en `/var/log/kinectd-firmware.log`.

### Menú de aplicaciones

El AppImage no instala solo una entrada de menú. Para agregar **kinectd** al menú de KDE/GNOME, ejecutá el instalador con la ruta del AppImage:

```bash
./packaging/install-desktop.sh dist/kinectd-0.1.3-x86_64.AppImage
```

Crea `~/.local/share/applications/kinectd.desktop`, instala el icono en
`~/.local/share/icons/hicolor/{scalable,256x256,128x128}/apps/kinectd.*` (el mismo
icono que usa la ventana de la app) y refresca el menú. Si movés el AppImage, volvé
a ejecutar el instalador con la ruta nueva. También acepta `--full` para llamar a
`packaging/install.sh`:

```bash
./packaging/install-desktop.sh --full kinectd-0.1.3-x86_64.AppImage
```

## Compilar y correr desde el código

```bash
cargo build --release -p kinectd -p kinectd-gui
./target/release/kinectd --device /dev/video10 &
./target/release/kinectd-gui
```

Dependencias por distro (nombres orientativos):

```bash
# Arch (libfreenect está en AUR: yay -S libfreenect / paru -S libfreenect)
# Usá linux-zen-headers / linux-lts-headers si corres otro kernel.
sudo pacman -S --needed base-devel rust clang libusb pkgconf v4l2loopback-dkms \
    linux-headers v4l-utils pipewire cabextract 7zip zenity

# Debian/Ubuntu
sudo apt install build-essential cargo libfreenect-dev libusb-1.0-0-dev \
    "linux-headers-$(uname -r)" v4l2loopback-dkms v4l-utils pipewire \
    cabextract p7zip-full zenity acl
```

## Permisos y cámara virtual

El repo incluye reglas de ejemplo. Para acceso sin root se recomienda `uaccess` (ACL de systemd-logind), no `MODE=0666`:

```bash
sudo install -Dm644 packaging/udev/90-kinectd.rules /etc/udev/rules.d/90-kinectd.rules
sudo udevadm control --reload-rules
sudo udevadm trigger

sudo install -Dm644 packaging/modprobe.d/kinectd.conf /etc/modprobe.d/kinectd.conf
sudo install -Dm644 packaging/modules-load.d/kinectd.conf /etc/modules-load.d/kinectd.conf
sudo modprobe v4l2loopback
```

Comprobá que aparezca el loopback:

```bash
v4l2-ctl --list-devices
# ...
# Kinect (platform:v4l2loopback-010):
#     /dev/video10
```

> Las reglas `uaccess` + `GROUP=video` y el cargado automático del módulo están incluidos
> en `packaging/install.sh` y validados en Arch. Si venís del proyecto original, las reglas
> viejas con `MODE=0666` también funcionan; no mezcles ambas. El módulo `v4l2loopback`
> debe estar cargado con `exclusive_caps=1`.

## Uso

En la GUI:

- **RGB / IR / Depth** cambian el stream del daemon. IR es gris real y depth usa un mapa de calor cálido.
- **Ajustes** guarda tema (oscuro por defecto), modo demo, calidad y aviso de firmware en `~/.config/kinectd/settings`; **Imagen** elige **Auto / Suave / Equilibrada / Nítida** y se aplica al daemon al abrir la app. Auto mide el CPU al arrancar.
- **Virtual** prende/apaga la cámara virtual; el resto de las apps la ven como una webcam.
- **La GUI no abre `/dev/video10`**: recibe el preview por `preview.sock`. Podés dejarla abierta mientras Discord/Chrome/Firefox usan la cámara.
- **Motor**: tilt y LED se aplican solos, con debounce; no hay botón “Aplicar”.
- **Firmware**: si `02bb` ya está, no hay popup. Si el Kinect vuelve a `02ad` (cada init o reconexión), sube el UAC cacheado **sin popup ni descarga**; udev y `kinectd.service` también lo hacen aunque no abras la GUI. El modal solo aparece la primera vez, cuando no hay firmware ni instalador cacheado: podés descargarlo, elegir un archivo local o marcar **«No volver a preguntar»** (se reactiva en **Ajustes → Firmware**). El botón **Archivo local** abre un selector nativo para elegir un `KinectRuntime-v1.8-Setup.exe` o un UAC `.bin`; valida SHA-256/header, lo cachea y lo sube sin descargar nada.

El daemon expone un socket local en `$XDG_RUNTIME_DIR/kinectd/control.sock` (0600):

```bash
printf 'status\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/kinectd/control.sock
printf 'mode ir\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/kinectd/control.sock
printf 'quality sharp\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/kinectd/control.sock
```

También podés fijar la calidad inicial por entorno:

```bash
KINECTD_QUALITY=auto|fast|balanced|sharp kinectd --device /dev/video10
```

## Cámara virtual en apps

- La cámara virtual entrega **MJPEG 640×480@30**. Es el formato que negocia el backend PipeWire de Discord y también funciona en Chrome y Firefox.
- **Chrome, Firefox y Discord Phoenix**: verificados con la GUI abierta. Discord abrió `640x480@30 Mjpeg` y entregó el primer frame; Chrome/Firefox se probaron con `getUserMedia`.
- **Discord**: si no aparece “Kinect”, reiniciá Discord una vez y elegilo en **User Settings → Voice & Video → Camera**. La GUI ya no compite por el dispositivo.
- **Una app por vez**: v4l2loopback permite un solo lector que haga streaming a la vez. Si Discord está usando la cámara, Chrome/Firefox no pueden abrirla en simultáneo; cerrá la app que la esté usando. La GUI ya no cuenta como lector.
- Si una app no ve el dispositivo, comprobá que el daemon esté escribiendo:
  ```bash
  v4l2-ctl -d /dev/video10 --list-formats-ext
  # YUYV 640x480 @ 30 fps
  ```

## Calidad de imagen

El Kinect entrega color en **Bayer GRBG 640×480**. En vez de dejar que libfreenect haga siempre el bilinear simple, el daemon pide el Bayer crudo y lo convierte con uno de estos modos:

| Modo | Algoritmo | Para qué |
|---|---|---|
| **Auto** (default) | mide al arrancar | elige VNG, PPG o bilinear según tu CPU |
| **Suave** | bilinear rápido | CPUs muy lentas / mínimo costo |
| **Equilibrada** | PPG | más detalle sin tanto costo |
| **Nítida** | VNG | mejor detalle en pelo, texto y bordes |

`Auto` corre un benchmark sintético de 640×480 al iniciar y elige el algoritmo de mayor calidad que entre en **25 ms** de presupuesto; así no asume una GPU ni un CPU puntual. En un CPU muy lento cae a bilinear. El modo efectivo aparece en el log y por `status`.

No usa GPU, IA ni OpenCV: `demosaic` es Rust puro y el fallback está en el mismo binario. En el equipo de desarrollo, el benchmark de `Auto` dio VNG ~7,6 ms, PPG ~6,0 ms y bilinear ~0,4 ms, con 30 fps estables; esos números son solo de referencia y no un requisito.

## Arquitectura

```
Kinect 1473
├── 02c2 hub
│   ├── 02ae cámara  → libfreenect async (camera-only)
│   │                  → Bayer→RGB (VNG/PPG/bilinear)
│   │                  → v4l2loopback /dev/video10 (apps, MJPEG)
│   │                  → preview.sock 0600 (GUI)
│   └── 02ad audio   → firmware UAC ──► 02bb
│                                         ├── UAC nativo → PipeWire (micrófono)
│                                         └── IF0/IF1 → motor/LED
└── GUI/CLI → control.sock + preview.sock (0600)
```

- **Cero root en runtime.** El daemon corre como usuario; udev `uaccess` le da acceso al USB.
- **Cero SHM/PID/socket global.** Video por v4l2loopback, preview por socket local, audio por PipeWire y control por socket 0600.
- **Camera-only.** libfreenect se abre con `FREENECT_DEVICE_CAMERA` para no reclamar `02bb`; así el motor y el audio conviven.
- **Firmware no bundleado.** Se descarga a pedido, se verifica SHA-256, se extrae con `cabextract` + `7z`, se cachea en `~/.local/share/kinectd/firmware/`; el instalador queda en `~/.cache/kinectd/` para reutilizarlo.
- **Sin firmware, la cámara funciona**; motor/LED y micrófono no.

## Firmware y licencia de Microsoft

El firmware UAC de Microsoft no forma parte del repositorio ni del AppImage. Si falta, la GUI ofrece descargar el **KinectRuntime v1.8** oficial, verificar su SHA-256, extraer el UAC y subirlo al Kinect. El instalador y el firmware quedan cacheados localmente; no se redistribuyen.

Sin firmware el Kinect aparece como `045e:02ad`; después de la subida, como `045e:02bb`. El firmware se carga en **RAM, no en flash**: por eso hay que reenviarlo en cada arranque o reconexión USB, pero el **download/extracción se hace una sola vez**. Con `packaging/install.sh`, el UAC validado se instala en `/usr/lib/firmware/kinect_uac_firmware.bin` y la regla `91-kinectd-autoload.rules` lo sube sola apenas enumera `02ad`, sin preguntar ni acceder a internet.

## Migración desde Kinect for Linux

Este proyecto nace de [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux) (MIT, C++/Qt6, `k4wd`, SHM, OpenNI2, MediaPipe). Se conservaron las cosas que funcionaban —IDs USB, protocolo del motor/LED, audio UAC, cámara, idea de cámara virtual y la experiencia de uso— y se reemplazó la arquitectura:

| Original | kinectd |
|---|---|
| Daemon root `k4wd` | Daemon de usuario |
| SHM para video/audio | v4l2loopback + PipeWire |
| `/dev/video100` | `/dev/video10` (estable pendiente) |
| Qt6 | eframe/egui |
| OpenNI2 + MediaPipe | Núcleo cámara/mic/motor; skeleton no portado |
| PulseAudio null-sink | UAC nativo por PipeWire |
| CMake/`setup.sh` | Cargo/AppImage |
| Bilinear de libfreenect | Bayer + VNG/PPG automático |

El repo original **no se borra ni se modifica**. Los consumidores de OpenNI2 y el skeleton tracking no son compatibles con este daemon; para eso seguí usando el proyecto original por ahora. Más detalle en [docs/MIGRACION.md](docs/MIGRACION.md).

Si venís del proyecto viejo, pará el servicio antes de probar este para que no peleen por el USB:

```bash
systemctl --user disable --now k4wd
```

## Estructura

```
Cargo.toml
crates/
  kinectd/           # daemon + socket de control
  kinectd-gui/       # GUI eframe/egui
  kinectd-video/     # libfreenect FFI + Bayer→RGB + IR/depth + YUYV
  kinectd-usb/       # motor/LED por rusb
  kinectd-firmware/  # validación, upload, descarga y extracción + bin kinectd-firmware-autoload
packaging/
  AppRun
  install.sh            # instalación completa (deps + módulo + udev + firmware + systemd + menú/icono)
  install-desktop.sh    # instala icono y .desktop del AppImage
  build-appimage.sh
  kinectd.desktop
  kinectd.svg / kinectd.png / kinectd-128.png   # icono de la app (menú y ventana)
  modprobe.d/kinectd.conf
  modules-load.d/kinectd.conf
  systemd/kinectd.service
  udev/90-kinectd.rules
  udev/91-kinectd-autoload.rules
docs/
  MIGRACION.md
  screenshot.png
assets/fonts/        # DejaVu Serif + licencia
```

## Problemas comunes

- **`LIBUSB_ERROR_BUSY` / la cámara no abre:** hay otro daemon o el `k4wd` viejo corriendo. Pará el servicio viejo, matá el proceso por PID y, si hace falta, desenchufá/enchufá el Kinect.
- **`/dev/video10` no existe:** ejecutá `./packaging/install.sh <AppImage>` (instala headers, DKMS y carga el módulo en cada arranque) o cargalo a mano con `sudo modprobe v4l2loopback` y revisá `v4l2-ctl --list-devices`. Si usás Secure Boot, los módulos DKMS hay que firmarlos.
- **La GUI no muestra imagen:** verificá que exista `$XDG_RUNTIME_DIR/kinectd/preview.sock` y que el daemon esté corriendo; la GUI ya no abre `/dev/video10`.
- **Discord/Chrome/Firefox no ven la cámara:** el daemon tiene que estar escribiendo (comprobá `v4l2-ctl -d /dev/video10 --list-formats-ext`); cerrá la app que ya esté usando el stream y reiniciá la que falla. v4l2loopback admite un solo lector de streaming; la GUI ya no compite.
- **Una app vieja no acepta MJPEG:** la cámara virtual entrega `MJPG`; si la app no lo soporta, todavía no hay fallback YUYV. Chrome, Firefox y Discord sí lo aceptan.
- **No aparece el micrófono:** necesita firmware (`02bb`) y PipeWire; buscá “Kinect USB Audio” en `wpctl status`.
- **El motor da `Busy`:** no uses la API `freenect_sync` ni el daemon viejo al mismo tiempo; `kinectd` abre la cámara en modo camera-only.
- **Se ve lento:** probá **Suave** o **Auto** en Ajustes; el modo Nítida usa VNG y necesita más CPU.

## Roadmap

- Nombre estable `/dev/kinect-camera`.
- Cold boot probado en otra distro.
- Probar 1414 y otros modelos.
- Evaluar upscale 2× opcional; no se incluyó para no romper compatibilidad en PCs lentas.
- Skeleton tracking: fuera del alcance actual; queda en el proyecto original.

## Créditos

- [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux) — proyecto original y base de la migración (MIT).
- [OpenKinect/libfreenect](https://github.com/OpenKinect/libfreenect) — acceso a la cámara y al motor.
- [libusb](https://libusb.info/) — USB.
- [eframe/egui](https://github.com/emilk/egui) — GUI.
- [demosaic](https://crates.io/crates/demosaic) — VNG/PPG/AHD en Rust.
- [v4l2loopback](https://github.com/v4l2loopback/v4l2loopback) y [PipeWire](https://pipewire.org/) — cámara virtual y audio.
- [DejaVu Fonts](https://dejavu-fonts.github.io/) — tipografía del wordmark.

Kinect es una marca de Microsoft. Este proyecto no está afiliado a Microsoft. El firmware de Microsoft no se distribuye con el código ni con el AppImage.

## Licencia

El código de `kinectd` es **MIT OR Apache-2.0**. Ver [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE) y [THIRD_PARTY.md](THIRD_PARTY.md). El proyecto original es MIT.

El AppImage incluye `libfreenect` (GPL-2.0-or-later en el build de Arch), `cabextract` (GPL-2.0-or-later) y `7-Zip` (LGPL-2.1-or-later); esos componentes conservan sus licencias. El firmware de Microsoft no se incluye.
