# Terceros

`kinectd` usa o empaqueta los siguientes componentes. Cada uno conserva su
licencia; la licencia MIT/Apache-2.0 de `kinectd` no reemplaza las de terceros.

| Componente | Uso | Licencia | Enlace |
|---|---|---|---|
| [Kinect for Linux](https://github.com/RexxColder/kinect-for-linux) | Proyecto original y referencia de hardware/UX | MIT | https://github.com/RexxColder/kinect-for-linux |
| [libfreenect](https://github.com/OpenKinect/libfreenect) | Cámara, motor y LED | GPL-2.0-or-later en el build de Arch; upstream ofrece Apache-2.0/GPL-2.0 | https://github.com/OpenKinect/libfreenect |
| [libusb](https://libusb.info/) | Acceso USB | LGPL-2.1-or-later | https://libusb.info/ |
| [eframe/egui](https://github.com/emilk/egui) | GUI | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| [demosaic](https://crates.io/crates/demosaic) | Debayer VNG/PPG/AHD en Rust | MIT OR Apache-2.0 | https://crates.io/crates/demosaic |
| [jpeg-encoder](https://crates.io/crates/jpeg-encoder) | Compresión MJPEG de la cámara virtual | (MIT OR Apache-2.0) AND IJG | https://crates.io/crates/jpeg-encoder |
| [DejaVu Fonts](https://dejavu-fonts.github.io/) | Tipografía del wordmark | Bitstream Vera / DejaVu | `assets/fonts/LICENSE` |
| [v4l2loopback](https://github.com/v4l2loopback/v4l2loopback) | Cámara virtual (módulo de kernel, no incluido) | GPL-2.0 | https://github.com/v4l2loopback/v4l2loopback |
| [PipeWire](https://pipewire.org/) | Audio (runtime, no incluido) | MIT / LGPL-2.1-or-later | https://pipewire.org/ |
| [cabextract](https://www.cabextract.org.uk/) | Extracción del instalador de Microsoft (incluido en el AppImage) | GPL-2.0-or-later | https://www.cabextract.org.uk/ |
| [7-Zip](https://www.7-zip.org/) | Extracción de CAB (incluido en el AppImage) | LGPL-2.1-or-later + restricción unRAR | https://www.7-zip.org/ |
| [Microsoft KinectRuntime](https://www.microsoft.com/en-us/download/details.aspx?id=40277) | Firmware UAC (descargado por el usuario, no incluido) | Propietaria de Microsoft | https://www.microsoft.com/en-us/download/details.aspx?id=40277 |

## Nota sobre el AppImage

El AppImage incluye `libfreenect.so`, `libfreenect_sync.so`, `cabextract` y
`7-Zip` para que la app funcione sin instalar esas dependencias. Esos
componentes siguen bajo sus propias licencias (GPL/LGPL), y el AppImage se
distribuye junto con el código fuente y los scripts de build de este repo.
El firmware UAC de Microsoft **no** se incluye ni se redistribuye: se descarga
a pedido desde el instalador oficial y se cachea localmente.

Nada de esto constituye asesoramiento legal; si vas a redistribuir el AppImage
en binario, revisá las obligaciones de cada licencia (especialmente GPL/LGPL).
