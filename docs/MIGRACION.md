# Migración desde Kinect for Linux

`kinectd` es la reescritura en Rust de [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux), el proyecto original en C++/Qt6 que llegó hasta la versión **v1.2.0** (julio de 2026). El repo original sigue publicado, con su historia, sus releases y su licencia MIT; este repo es el sucesor limpio.

El código original **no se copia acá**. Se mantiene en su repositorio para no duplicar historia ni arrastrar la arquitectura vieja; lo que se conserva es el conocimiento de hardware, el protocolo, la experiencia de uso y la atribución.

## El proyecto original

Kinect for Linux ofrecía:

- daemon **`k4wd`** con root, que abría el USB y repartía video/profundidad/audio por SHM;
- **GUI Qt6** con vista de cámara, motor, audio y tracking;
- **driver OpenNI2** (`libK4WDriver.so`) para Processing, NiTE y otras apps;
- **skeleton tracking** con MediaPipe Pose;
- cámara virtual en `/dev/video100` y audio por un **null-sink de PulseAudio**;
- `setup.sh`, CMake, reglas udev con `MODE=0666` y servicio systemd.

![GUI original de Kinect for Linux](migracion/original-preview.png)

*La GUI original (Qt6), captura del repo [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux).*

## Por qué la reescritura

La arquitectura vieja funcionaba, pero tenía costos altos:

- el daemon necesitaba root para abrir el USB;
- SHM, PID y socket global hacían difícil el aislamiento y el empaquetado;
- Qt6/OpenCV/OpenNI2/MediaPipe sumaban dependencias y tamaño;
- el `setup.sh` y las reglas `0666` no eran una instalación ideal;
- el daemon reclamaba el dispositivo de audio `02bb`, lo que complicaba el motor.

La reescritura busca lo mismo con menos piezas: daemon de usuario, video por v4l2loopback, audio por PipeWire, control por un socket 0600 y un AppImage chico.

## Qué se conservó

- Los IDs USB del Kinect v1 (`045e:02c2`, `02ae`, `02ad`, `02bb`) y el flujo de firmware UAC.
- El protocolo del motor/LED por `02bb` IF0/IF1.
- La idea de cámara virtual por v4l2loopback.
- El audio UAC nativo (sin null-sink).
- La cámara RGB 640×480, IR y depth.
- La experiencia de uso: preview grande, motor con debounce, estado de firmware/micrófono.
- La licencia MIT y la atribución al proyecto original.

## Qué cambió

| Área | Kinect for Linux | kinectd |
|---|---|---|
| Lenguaje | C++ | Rust |
| GUI | Qt6 | eframe/egui |
| Daemon | `k4wd` con root | `kinectd` como usuario |
| Video | SHM + V4L2 | libfreenect async → v4l2loopback MJPEG + `preview.sock` para la GUI |
| Audio | PulseAudio null-sink | UAC nativo → PipeWire |
| Control | `/tmp/k4w.sock` | `$XDG_RUNTIME_DIR/kinectd/control.sock` (0600) |
| Cámara virtual | `/dev/video100` | `/dev/video10` (nombre estable pendiente) |
| OpenNI2 | `libK4WDriver.so` | No incluido |
| Skeleton | MediaPipe Pose | No portado |
| Firmware | Instalador/setup | Descarga/extracción/validación a pedido |
| Empaquetado | CMake + `setup.sh` | Cargo + AppImage |
| Debayer | Bilinear de libfreenect | Bayer crudo + VNG/PPG/bilinear automático |
| Permisos | udev `MODE=0666` | udev `uaccess` (incluido, pendiente de validar) |

## Compatibilidad

- **El repo original sigue siendo la opción** si necesitás OpenNI2, Processing/SimpleOpenNI o skeleton tracking. `kinectd` no implementa esa capa todavía.
- **No corras `k4wd` y `kinectd` al mismo tiempo.** Los dos quieren reclamar `02ae`; el segundo da `LIBUSB_ERROR_BUSY`. Pará el servicio viejo:
  ```bash
  systemctl --user disable --now k4wd
  ```
- **Las reglas udev no se migran automáticamente.** El proyecto original usaba `MODE=0666`; acá se recomienda `uaccess`. Si tenés las viejas, funcionan, pero no mezcles ambas.
- **El firmware no se migra solo.** `kinectd` usa su propio cache en `~/.local/share/kinectd/firmware/`; si el UAC no está, la GUI lo descarga/extrae del instalador oficial.
- **La configuración de la GUI vieja no se importa.** El nuevo proyecto arranca con valores por defecto.
- **El nombre del dispositivo cambia.** `/dev/video100` → `/dev/video10`. Si una app tenía el path viejo hardcodeado, hay que actualizarlo.
- **El repo original no se borra ni se modifica.** Esta migración es un proyecto nuevo, no un fork con historia compartida.

## Qué falta para cerrar la migración

1. Instalador con systemd de usuario, udev `uaccess` y `/dev/kinect-camera` estable.
2. Cold boot completo en un sistema limpio: `02ad` → descarga/extracción → subida → `02bb`.
3. Probar 1414 y otras distros.
4. Evaluar si el skeleton tracking se porta como módulo aparte; hoy no está en el alcance.

## Créditos

- [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux) — proyecto original, MIT, Copyright (c) 2026 Kinect for Linux Contributors.
- [OpenKinect/libfreenect](https://github.com/OpenKinect/libfreenect), [libusb](https://libusb.info/), [eframe/egui](https://github.com/emilk/egui), [demosaic](https://crates.io/crates/demosaic), [v4l2loopback](https://github.com/v4l2loopback/v4l2loopback), [PipeWire](https://pipewire.org/) y [DejaVu Fonts](https://dejavu-fonts.github.io/).

Kinect es una marca de Microsoft. Este proyecto no está afiliado a Microsoft y no redistribuye firmware propietario.
