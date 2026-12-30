# kinectd v0.1.3 — firmware UAC cacheado sin preguntas + daemon en el init

## Qué se repara

En v0.1.1/v0.1.2 el Kinect volvía a aparecer como `045e:02ad` en cada arranque o
reconexión y la GUI mostraba el modal de «Motor y micrófono requieren firmware /
Descargar y activar», aunque el instalador y el UAC ya estuvieran cacheados. Además
el daemon lo arrancaba `AppRun` y moría al cerrar la ventana.

**Aclaración de hardware:** el UAC de Microsoft se carga en **RAM** (`02ad` → `02bb`),
no se graba en flash. Por eso el archivo se descarga/extrae **una sola vez**, pero hay
que **reenviarlo** al dispositivo en cada init o replug. v0.1.3 automatiza esa subida
de forma silenciosa usando solo el caché local.

## Cambios

- **`kinectd-firmware`**: nueva `ensure_firmware_cached()`, que resuelve el UAC
  exclusivamente desde archivos locales (UAC validado o `KinectRuntime-v1.8-Setup.exe`
  ya cacheado, extrayéndolo con `cabextract` + `7z` si hiciera falta). Nunca descarga.
- **Nuevo binario `kinectd-firmware-autoload`**: valida SHA-256/header, usa `flock`
  para no duplicar subidas concurrentes y reintenta la subida `02ad` → `02bb`.
- **udev `91-kinectd-autoload.rules`**: al enumerarse `045e:02ad`, lanza el cargador
  automático; funciona en cold boot y al replugar, aunque no abras la GUI.
- **Systemd de usuario `kinectd.service`** (`WantedBy=default.target`, `Restart=always`):
  deja el daemon abierto durante toda la sesión y lo levanta al iniciar sesión.
- **`AppRun`**: detecta `kinectd.service` activo y **no** mata el daemon al cerrar
  la GUI; si no hay servicio, sigue con el fallback de siempre y además dispara
  la auto-inyección silenciosa del UAC cacheado.
- **GUI**: auto-inyección con `ensure_firmware_cached()` (también reutiliza el
  instalador cacheado), **ajustes persistentes** en `~/.config/kinectd/settings`
  (tema **oscuro por defecto**, modo demo, calidad y aviso de firmware; la calidad
  guardada se aplica al daemon al abrir la app), opción **«No volver a preguntar»**
  en el modal y reversible desde **Ajustes → Firmware**. El modal solo aparece si
  no existe ningún firmware cacheado y el usuario no lo desactivó.
- **`packaging/install.sh`**: instala el UAC validado en `/usr/lib/firmware/kinect_uac_firmware.bin`
  (desde el caché, sin descargar), el binario autoload en `/usr/local/bin/`, la regla
  udev, el servicio de usuario, la AppDir estable en `~/.local/share/kinectd/app` y
  habilita/arranca el servicio.
- `build-appimage.sh` incluye `kinectd-firmware-autoload` en el AppImage; versiones
  actualizadas a `0.1.3` en el footer de la GUI, README e instaladores.

## Instalar / actualizar

```bash
tar -xzf kinectd-0.1.3-linux-x86_64.tar.gz
./packaging/install.sh
```

Si ya tenías v0.1.1/v0.1.2 instalado, alcanza con ejecutar `install.sh` con el
AppImage nuevo: reemplaza la regla udev, instala el servicio y no vuelve a bajar
el KinectRuntime.

## Verificación

```bash
systemctl --user status kinectd.service
lsusb | grep 045e                 # debe mostrar 045e:02bb (Kinect Audio)
printf 'status\n' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/kinectd/control.sock
v4l2-ctl --list-devices           # /dev/video10
```

Logs: `~/.cache/kinectd/kinectd-appimage.log` (daemon) y
`/var/log/kinectd-firmware.log` (carga automática de UAC).
