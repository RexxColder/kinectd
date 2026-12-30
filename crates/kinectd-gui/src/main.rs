use std::sync::atomic::{AtomicBool, Ordering};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kinectd_usb::{Led as UsbLed, Motor};
use kinectd_video::Quality as VideoQuality;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin,
    Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2,
};

const ACCENT: Color32 = Color32::from_rgb(217, 119, 87);
const ACCENT_DARK: Color32 = Color32::from_rgb(184, 92, 63);
const WARN: Color32 = Color32::from_rgb(197, 138, 58);
const ERROR: Color32 = Color32::from_rgb(184, 92, 92);
const SUCCESS: Color32 = Color32::from_rgb(94, 139, 106);
const REC: Color32 = Color32::from_rgb(192, 80, 77);
const SERIF: &str = "serif";

/// Ajustes persistentes de la GUI (tema, demo, calidad y aviso de firmware).
/// Se guardan en `$XDG_CONFIG_HOME/kinectd/settings` (o `~/.config/kinectd/settings`)
/// en formato `clave=valor`, sin dependencias extra.
#[derive(Clone, Copy)]
struct Settings {
    dark: bool,
    demo: bool,
    quality: VideoQuality,
    skip_firmware_prompt: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true, // Tema oscuro por defecto
            demo: true,
            quality: VideoQuality::Auto,
            skip_firmware_prompt: false,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kinectd").join("settings"))
}

fn legacy_skip_prompt_marker() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kinectd").join("skip-firmware-prompt"))
}

impl Settings {
    fn load() -> Self {
        let mut s = Self::default();
        // Migración desde v0.1.3: el aviso se guardaba en un archivo marcador.
        s.skip_firmware_prompt = legacy_skip_prompt_marker()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let Some(path) = settings_path() else {
            return s;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return s;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match (key.trim(), value.trim()) {
                ("dark", v) => s.dark = v == "true" || v == "1",
                ("demo", v) => s.demo = v == "true" || v == "1",
                ("quality", v) => {
                    if let Some(q) = VideoQuality::from_str(v) {
                        s.quality = q;
                    }
                }
                ("skip_firmware_prompt", v) => {
                    s.skip_firmware_prompt = v == "true" || v == "1";
                }
                _ => {}
            }
        }
        s
    }

    fn save(&self) {
        let Some(path) = settings_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let content = format!(
            "dark={}\ndemo={}\nquality={}\nskip_firmware_prompt={}\n",
            self.dark,
            self.demo,
            self.quality.as_str(),
            self.skip_firmware_prompt,
        );
        let tmp = path.with_extension("settings.tmp");
        if std::fs::write(&tmp, content).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
        // Migración: el marcador viejo ya no es necesario.
        if let Some(marker) = legacy_skip_prompt_marker() {
            let _ = std::fs::remove_file(marker);
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    surface: Color32,
    surface2: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(30, 29, 26),
            surface: Color32::from_rgb(38, 37, 33),
            surface2: Color32::from_rgb(48, 46, 41),
            border: Color32::from_rgb(61, 58, 52),
            text: Color32::from_rgb(237, 232, 223),
            muted: Color32::from_rgb(163, 155, 142),
        }
    } else {
        Palette {
            bg: Color32::from_rgb(244, 241, 234),
            surface: Color32::from_rgb(251, 249, 244),
            surface2: Color32::from_rgb(239, 234, 224),
            border: Color32::from_rgb(226, 218, 205),
            text: Color32::from_rgb(43, 41, 37),
            muted: Color32::from_rgb(124, 117, 106),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CameraMode {
    Rgb,
    Ir,
    Depth,
}

impl CameraMode {
    fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Ir => "IR",
            Self::Depth => "Depth",
        }
    }

    fn cmd(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Ir => "ir",
            Self::Depth => "depth",
        }
    }
}

fn quality_label(quality: VideoQuality) -> &'static str {
    match quality {
        VideoQuality::Auto => "Auto",
        VideoQuality::Fast => "Suave",
        VideoQuality::Balanced => "Equilibrada",
        VideoQuality::Sharp => "Nítida",
    }
}

#[derive(Clone, PartialEq, Eq)]
enum FirmwareState {
    Loaded,
    Missing,
    NoDevice,
    Downloading,
    Uploading,
    WaitingReconnect,
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotorState {
    Idle,
    Pending,
    Applying,
    WaitingReconnect,
}

enum MotorCommand {
    Tilt(f64),
    Led(UsbLed),
}

enum MotorEvent {
    Done,
    Error(String),
}

enum FirmwareEvent {
    Progress { progress: f32, phase: String },
    Done,
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Led {
    Off,
    Green,
    Red,
}

impl Led {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Green => "Verde",
            Self::Red => "Rojo",
        }
    }
}

fn usb_led(led: Led) -> UsbLed {
    match led {
        Led::Off => UsbLed::Off,
        Led::Green => UsbLed::Green,
        Led::Red => UsbLed::Red,
    }
}

struct KinectApp {
    preview: Option<egui::TextureHandle>,
    mode: CameraMode,
    quality: VideoQuality,
    virtual_cam: bool,
    recording: bool,
    firmware: FirmwareState,
    show_firmware_modal: bool,
    skip_firmware_prompt: bool,
    show_settings: bool,
    eula_accepted: bool,
    progress: f32,
    toast: Option<(String, Instant)>,
    last_update: Instant,
    fps: f32,
    dark: bool,
    demo: bool,
    tilt: f32,
    led: Led,
    mic_level: f32,
    latest_frame: Arc<Mutex<Option<Vec<u8>>>>,
    capture_stop: Arc<AtomicBool>,
    real_camera: bool,
    motor_state: MotorState,
    motor_change_at: Option<Instant>,
    reconnect_until: Option<Instant>,
    last_fw_check: Instant,
    motor_tx: Sender<MotorCommand>,
    motor_rx: Receiver<MotorEvent>,
    sent_tilt: f64,
    sent_led: UsbLed,
    motor_pending: u32,
    firmware_tx: Sender<FirmwareEvent>,
    firmware_rx: Receiver<FirmwareEvent>,
    firmware_phase: String,
}

impl KinectApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let settings = Settings::load();
        apply_style(&cc.egui_ctx, settings.dark);
        let latest_frame = Arc::new(Mutex::new(None));
        let capture_stop = Arc::new(AtomicBool::new(false));
        start_preview_thread(cc.egui_ctx.clone(), latest_frame.clone(), capture_stop.clone());
        let (motor_tx, motor_rx) = start_motor_worker();
        let (firmware_tx, firmware_rx) = mpsc::channel();
        let firmware = detect_firmware_state();
        let mut app = Self {
            preview: Some(make_test_pattern(&cc.egui_ctx)),
            mode: CameraMode::Rgb,
            quality: settings.quality,
            virtual_cam: true,
            recording: false,
            firmware,
            show_firmware_modal: false,
            skip_firmware_prompt: settings.skip_firmware_prompt,
            show_settings: false,
            eula_accepted: false,
            progress: 0.0,
            toast: None,
            last_update: Instant::now(),
            fps: 30.0,
            dark: settings.dark,
            demo: settings.demo,
            tilt: 0.0,
            led: Led::Green,
            mic_level: 0.0,
            latest_frame,
            capture_stop,
            real_camera: false,
            motor_state: MotorState::Idle,
            motor_change_at: None,
            reconnect_until: None,
            last_fw_check: Instant::now(),
            motor_tx,
            motor_rx,
            sent_tilt: 0.0,
            sent_led: UsbLed::Green,
            motor_pending: 0,
            firmware_tx,
            firmware_rx,
            firmware_phase: String::new(),
        };
        // Aplicamos la calidad guardada al daemon y migramos/creamos el archivo
        // de ajustes (tema oscuro por defecto en la primera ejecución).
        let _ = app.send_quality_silent(app.quality);
        app.save_settings();
        if matches!(app.firmware, FirmwareState::Missing) {
            app.start_auto_firmware();
        }
        app
    }

    fn p(&self) -> Palette {
        palette(self.dark)
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + Duration::from_secs(4)));
    }

    /// Auto-inyección silenciosa: si el UAC (o el instalador) ya está cacheado,
    /// lo sube sin popup en cada init del dispositivo. Si no hay nada cacheado,
    /// recién muestra el modal para aceptar licencia/descargar (y solo si el
    /// usuario no eligió «No volver a preguntar»).
    fn start_auto_firmware(&mut self) {
        if matches!(
            self.firmware,
            FirmwareState::Downloading | FirmwareState::Uploading | FirmwareState::WaitingReconnect
        ) {
            return;
        }
        let image = match kinectd_firmware::ensure_firmware_cached(|_| {}) {
            Ok(image) => image,
            Err(_) => {
                // Sin firmware cacheado: modal solo en la primera vez, salvo
                // que el usuario haya pedido que no se le vuelva a preguntar.
                if !self.skip_firmware_prompt {
                    self.show_firmware_modal = true;
                }
                return;
            }
        };
        self.firmware = FirmwareState::Uploading;
        self.progress = 0.70;
        self.firmware_phase = "Cargando firmware UAC en el Kinect…".to_owned();
        self.reconnect_until = None;
        self.motor_state = MotorState::Idle;
        self.show_firmware_modal = false;
        let tx = self.firmware_tx.clone();
        std::thread::spawn(move || {
            upload_firmware_image(image, tx);
        });
        // Silent: sin modal ni toast; el estado se ve en la barra inferior.
    }

    fn start_download(&mut self) {
        self.firmware = FirmwareState::Downloading;
        self.progress = 0.0;
        self.firmware_phase = "Preparando firmware…".to_owned();
        self.reconnect_until = None;
        self.motor_state = MotorState::Idle;
        self.show_firmware_modal = true;
        let tx = self.firmware_tx.clone();
        std::thread::spawn(move || {
            let image = match kinectd_firmware::load_default() {
                Ok(image) => image,
                Err(_) => {
                    let result = kinectd_firmware::ensure_firmware(|event| {
                        use kinectd_firmware::InstallEvent;
                        let (progress, phase) = match event {
                            InstallEvent::Downloading { received, total } => {
                                let ratio = received as f64 / total.max(1) as f64;
                                (
                                    0.55 * ratio as f32,
                                    format!(
                                        "Descargando KinectRuntime… {:.0}%",
                                        ratio * 100.0
                                    ),
                                )
                            }
                            InstallEvent::VerifyingInstaller => {
                                (0.58, "Verificando instalador…".to_owned())
                            }
                            InstallEvent::Extracting => {
                                (0.63, "Extrayendo UACFirmware…".to_owned())
                            }
                            InstallEvent::VerifyingFirmware => {
                                (0.67, "Verificando firmware…".to_owned())
                            }
                            InstallEvent::Done => {
                                (0.70, "Firmware listo".to_owned())
                            }
                        };
                        let _ = tx.send(FirmwareEvent::Progress { progress, phase });
                    });
                    match result {
                        Ok(image) => image,
                        Err(err) => {
                            let _ = tx.send(FirmwareEvent::Error(err));
                            return;
                        }
                    }
                }
            };
            upload_firmware_image(image, tx);
        });
    }

    /// Abre el selector nativo de archivos para usar un KinectRuntime.exe o un
    /// UAC .bin ya descargado, sin depender de la descarga automática.
    fn pick_local_firmware(&mut self) {
        let start_dir = kinectd_firmware::cache_dir()
            .ok()
            .filter(|p| p.is_dir())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from));
        let mut dialog = rfd::FileDialog::new()
            .set_title("Seleccionar firmware o instalador de Kinect")
            .add_filter("Firmware / instalador Kinect", &["bin", "exe"])
            .add_filter("Todos los archivos", &["*"]);
        if let Some(dir) = start_dir {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.start_local_file(path);
        }
    }

    fn start_local_file(&mut self, path: PathBuf) {
        self.firmware = FirmwareState::Downloading;
        self.progress = 0.0;
        self.firmware_phase = format!(
            "Abriendo {}…",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.reconnect_until = None;
        self.motor_state = MotorState::Idle;
        self.show_firmware_modal = true;
        let tx = self.firmware_tx.clone();
        std::thread::spawn(move || {
            let image = match prepare_local_firmware(&path, |progress, phase| {
                let _ = tx.send(FirmwareEvent::Progress { progress, phase });
            }) {
                Ok(image) => image,
                Err(err) => {
                    let _ = tx.send(FirmwareEvent::Error(err));
                    return;
                }
            };
            upload_firmware_image(image, tx);
        });
    }

    fn queue_motor_change(&mut self) {
        self.motor_change_at = Some(Instant::now());
        self.motor_state = MotorState::Pending;
    }

    fn set_daemon_mode(&mut self, mode: CameraMode) {
        self.mode = mode;
        let path = match control_path() {
            Ok(path) => path,
            Err(err) => {
                self.toast(err);
                return;
            }
        };
        match UnixStream::connect(&path) {
            Ok(mut stream) => {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                if let Err(err) = stream.write_all(
                    format!("mode {}\n", mode.cmd()).as_bytes(),
                ) {
                    self.toast(format!("No pude cambiar el modo: {err}"));
                }
            }
            Err(err) => {
                self.toast(format!(
                    "kinectd no responde en {}: {err}",
                    path.display()
                ));
            }
        }
    }

    fn save_settings(&self) {
        Settings {
            dark: self.dark,
            demo: self.demo,
            quality: self.quality,
            skip_firmware_prompt: self.skip_firmware_prompt,
        }
        .save();
    }

    /// Envía la calidad al daemon sin mostrar toasts (al arrancar la GUI).
    fn send_quality_silent(&self, quality: VideoQuality) -> Result<(), String> {
        let path = control_path()?;
        let mut stream = UnixStream::connect(&path)
            .map_err(|err| format!("kinectd no responde en {}: {err}", path.display()))?;
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        stream
            .write_all(format!("quality {}\n", quality.as_str()).as_bytes())
            .map_err(|err| format!("No pude cambiar la calidad: {err}"))
    }

    fn set_daemon_quality(&mut self, quality: VideoQuality) {
        self.quality = quality;
        self.save_settings();
        if let Err(err) = self.send_quality_silent(quality) {
            self.toast(err);
        }
    }

    fn camera_ui(&mut self, ui: &mut egui::Ui) {
        let p = self.p();
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(p.bg))
            .show(ui, |ui| {
                let preview = ui.max_rect();

                if let Some(tex) = &self.preview {
                    let source = tex.resolution_vec2();
                    let target_aspect = preview.width() / preview.height().max(1.0);
                    let source_aspect = source.x / source.y.max(1.0);
                    let uv = if target_aspect > source_aspect {
                        let visible = source_aspect / target_aspect;
                        let y0 = (1.0 - visible) * 0.5;
                        Rect::from_min_max(pos2(0.0, y0), pos2(1.0, 1.0 - y0))
                    } else {
                        let visible = target_aspect / source_aspect;
                        let x0 = (1.0 - visible) * 0.5;
                        Rect::from_min_max(pos2(x0, 0.0), pos2(1.0 - x0, 1.0))
                    };
                    ui.painter()
                        .image(tex.id(), preview, uv, Color32::WHITE);
                } else {
                    ui.painter().rect_filled(preview, CornerRadius::same(0), p.surface2);
                }

                self.overlay_brand(ui, preview);
                self.overlay_top_right(ui, preview);
                self.overlay_mic(ui, preview);
                self.overlay_motor(ui, preview);
                self.overlay_dock(ui, preview);

                let version = env!("CARGO_PKG_VERSION");
                let footer = if self.real_camera {
                    format!("USB 1-1.2 · v{version}")
                } else if self.demo {
                    format!("DEMO · USB 1-1.2 · v{version}")
                } else {
                    format!("SIN SEÑAL · USB 1-1.2 · v{version}")
                };
                ui.painter().text(
                    pos2(preview.right() - 18.0, preview.bottom() - 10.0),
                    Align2::RIGHT_BOTTOM,
                    footer,
                    FontId::monospace(9.0),
                    p.muted,
                );
            });
    }

    fn overlay_brand(&mut self, ui: &mut egui::Ui, preview: Rect) {
        let p = self.p();
        let rect = Rect::from_min_size(preview.min + vec2(18.0, 18.0), vec2(260.0, 58.0));
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_width(rect.width());
            glass_frame(p, self.dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    logo(ui, p);
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("kinectd").font(serif(21.0)).color(p.text));
                        ui.label(
                            RichText::new("Kinect 1473 · 02ae")
                                .size(10.0)
                                .color(p.muted),
                        );
                    });
                });
            });
        });
    }

    fn overlay_top_right(&mut self, ui: &mut egui::Ui, preview: Rect) {
        let p = self.p();
        let rect = Rect::from_min_size(
            pos2(preview.right() - 110.0, preview.top() + 18.0),
            vec2(92.0, 40.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_width(rect.width());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                glass_frame(p, self.dark).show(ui, |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Ajustes").size(10.5).color(p.muted),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE),
                        )
                        .clicked()
                    {
                        self.show_settings = true;
                    }
                });
            });
        });
    }

    fn overlay_mic(&mut self, ui: &mut egui::Ui, preview: Rect) {
        let p = self.p();
        let (status, color) = match &self.firmware {
            FirmwareState::Loaded => ("UAC listo", SUCCESS),
            FirmwareState::Downloading | FirmwareState::Uploading => {
                ("Cargando firmware", ACCENT)
            }
            FirmwareState::WaitingReconnect => ("Reconectando…", ACCENT),
            FirmwareState::Missing | FirmwareState::Error(_) => ("Requiere firmware", WARN),
            FirmwareState::NoDevice => ("Sin Kinect", WARN),
        };
        let rect = Rect::from_min_size(
            pos2(preview.left() + 18.0, preview.top() + 88.0),
            vec2(222.0, 50.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_width(rect.width());
            glass_frame(p, self.dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    mic_icon(ui, color);
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Micrófono").size(9.5).color(p.muted));
                        ui.label(RichText::new(status).size(10.5).strong().color(color));
                    });
                    if matches!(self.firmware, FirmwareState::Loaded) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            level_bars(ui, self.mic_level, color);
                        });
                    }
                });
            });
        });
    }

    fn overlay_motor(&mut self, ui: &mut egui::Ui, preview: Rect) {
        let p = self.p();
        let rect = Rect::from_min_size(
            pos2(preview.right() - 260.0, preview.top() + 74.0),
            vec2(242.0, 164.0),
        );

        if matches!(self.firmware, FirmwareState::Loaded) {
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.set_width(rect.width());
                glass_frame(p, self.dark).show(ui, |ui| {
                    ui.set_width(208.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Motor").size(11.0).strong().color(p.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            match self.motor_state {
                                MotorState::Idle => {
                                    ui.label(
                                        RichText::new("Auto")
                                            .size(9.0)
                                            .color(p.muted),
                                    );
                                }
                                MotorState::Pending | MotorState::Applying => {
                                    ui.add(
                                        egui::Spinner::new().size(10.0).color(ACCENT),
                                    );
                                    ui.label(
                                        RichText::new("Aplicando…")
                                            .size(9.0)
                                            .color(ACCENT),
                                    );
                                }
                                MotorState::WaitingReconnect => {
                                    ui.add(
                                        egui::Spinner::new().size(10.0).color(WARN),
                                    );
                                    ui.label(
                                        RichText::new("Reconectando…")
                                            .size(9.0)
                                            .color(WARN),
                                    );
                                }
                            }
                            ui.label(
                                RichText::new(format!("{:.0}°", self.tilt))
                                    .monospace()
                                    .size(10.0)
                                    .color(ACCENT_DARK),
                            );
                        });
                    });
                    let enabled = self.motor_state != MotorState::WaitingReconnect;
                    ui.add_enabled_ui(enabled, |ui| {
                        let slider = ui.add(
                            egui::Slider::new(&mut self.tilt, -30.0..=30.0)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                        if slider.changed() {
                            self.queue_motor_change();
                        }
                        ui.horizontal(|ui| {
                            for led in [Led::Off, Led::Green, Led::Red] {
                                if ui
                                    .selectable_label(self.led == led, led.label())
                                    .clicked()
                                {
                                    self.led = led;
                                    self.queue_motor_change();
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Centrar").size(9.5).color(p.muted),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .clicked()
                                {
                                    self.tilt = 0.0;
                                    self.queue_motor_change();
                                }
                            });
                        });
                    });
                });
            });
        } else {
            let waiting = matches!(self.firmware, FirmwareState::WaitingReconnect);
            let small = Rect::from_min_size(rect.min, vec2(rect.width(), 70.0));
            ui.scope_builder(UiBuilder::new().max_rect(small), |ui| {
                ui.set_width(small.width());
                glass_frame(p, self.dark).show(ui, |ui| {
                    ui.set_width(208.0);
                    ui.horizontal(|ui| {
                        if waiting {
                            ui.add(egui::Spinner::new().size(16.0).color(ACCENT));
                        } else {
                            warning_icon(ui, WARN);
                        }
                        ui.add_space(2.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Motor")
                                    .size(10.0)
                                    .strong()
                                    .color(p.text),
                            );
                            ui.label(
                                RichText::new(if waiting {
                                    "Reconectando…"
                                } else {
                                    "Requiere firmware"
                                })
                                .size(9.5)
                                .color(if waiting { ACCENT } else { WARN }),
                            );
                        });
                        if !waiting {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Cargar")
                                                .size(9.5)
                                                .strong()
                                                .color(WARN),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE),
                                    )
                                    .clicked()
                                {
                                    self.show_firmware_modal = true;
                                }
                            });
                        }
                    });
                });
            });
        }
    }

    fn overlay_dock(&mut self, ui: &mut egui::Ui, preview: Rect) {
        let p = self.p();
        let width = (preview.width() - 48.0).clamp(420.0, 620.0);
        let rect = Rect::from_center_size(
            pos2(preview.center().x, preview.bottom() - 70.0),
            vec2(width, 52.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_width(rect.width());
            glass_frame(p, self.dark).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    for mode in [CameraMode::Rgb, CameraMode::Ir, CameraMode::Depth] {
                        let selected = self.mode == mode;
                        let text = RichText::new(mode.label())
                            .size(10.0)
                            .color(if selected { ACCENT_DARK } else { p.muted });
                        let btn = egui::Button::new(text)
                            .fill(if selected {
                                ACCENT.gamma_multiply(0.14)
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                        if ui.add(btn).clicked() {
                            self.set_daemon_mode(mode);
                        }
                    }

                    ui.add_space(3.0);
                    ui.separator();
                    ui.add_space(3.0);

                    if ui
                        .add(
                            egui::Button::new(RichText::new("Foto").size(10.5).color(p.text))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                        )
                        .clicked()
                    {
                        self.toast("Foto capturada (demo)");
                    }

                    let rec_label = if self.recording { "Detener" } else { "REC" };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(rec_label).size(10.5).strong().color(REC),
                            )
                            .fill(REC.gamma_multiply(0.10))
                            .stroke(Stroke::new(1.0, REC.gamma_multiply(0.30)))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        self.recording = !self.recording;
                        self.toast(if self.recording {
                            "Grabando (demo)"
                        } else {
                            "Grabación detenida"
                        });
                    }

                    ui.add_space(3.0);
                    ui.separator();
                    ui.add_space(3.0);

                    ui.label(RichText::new("Virtual").size(9.5).color(p.muted));
                    toggle_switch(ui, &mut self.virtual_cam, p);
                    if self.virtual_cam {
                        ui.label(
                            RichText::new("LIVE")
                                .size(8.5)
                                .strong()
                                .color(ACCENT_DARK),
                        );
                    }
                });
            });
        });
    }

    fn firmware_modal(&mut self, ctx: &egui::Context) {
        if !self.show_firmware_modal {
            return;
        }
        let p = self.p();
        let busy = matches!(
            self.firmware,
            FirmwareState::Downloading | FirmwareState::Uploading
        );
        let waiting = matches!(self.firmware, FirmwareState::WaitingReconnect);

        egui::Window::new("firmware_modal")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(
                Frame::NONE
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::symmetric(26, 24))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(if self.dark { 160 } else { 50 }),
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.horizontal(|ui| {
                    if waiting {
                        ui.add(egui::Spinner::new().size(26.0).color(ACCENT));
                    } else {
                        warning_icon(ui, WARN);
                    }
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if waiting {
                                "Esperando a que el Kinect vuelva"
                            } else {
                                "Motor y micrófono requieren firmware"
                            })
                            .font(serif(19.0))
                            .color(p.text),
                        );
                        ui.label(
                            RichText::new(if waiting {
                                "El firmware se está aplicando."
                            } else {
                                "La cámara ya está funcionando."
                            })
                            .size(11.5)
                            .color(p.muted),
                        );
                    });
                });

                if !waiting {
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(
                            "El firmware UAC de Microsoft (145,9 KB) habilita motor/LED y micrófono. \
                             Se extrae del instalador oficial (116 MB) y no se distribuye con la app.",
                        )
                        .size(12.0)
                        .color(p.text),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "El UAC se guarda en ~/.local/share/kinectd/firmware/ y se reutiliza en cada init. \
                             El instalador queda en ~/.cache/kinectd/ para no volver a bajarlo.",
                        )
                        .size(10.5)
                        .color(p.muted),
                    );
                }

                ui.add_space(14.0);
                if waiting {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(16.0).color(ACCENT));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Reconectando con el Kinect…")
                                .size(12.0)
                                .color(p.text),
                        );
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "El dispositivo se está reiniciando para aplicar el firmware. \
                             Esto puede tardar unos segundos; no hace falta desconectarlo.",
                        )
                        .size(11.0)
                        .color(p.muted),
                    );
                    ui.add_space(10.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Seguir en segundo plano")
                                    .size(11.0)
                                    .color(p.text),
                            )
                            .fill(p.surface2)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        self.show_firmware_modal = false;
                        self.toast("Esperando al Kinect en segundo plano…");
                    }
                } else if busy {
                    ui.label(
                        RichText::new(&self.firmware_phase)
                            .size(11.5)
                            .color(ACCENT),
                    );
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(4), p.surface2);
                    let fill = Rect::from_min_size(
                        rect.min,
                        vec2(rect.width() * self.progress, rect.height()),
                    );
                    ui.painter()
                        .rect_filled(fill, CornerRadius::same(4), ACCENT);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", self.progress * 100.0))
                                .monospace()
                                .size(10.5)
                                .color(p.muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Cancelar").clicked() {
                                self.firmware = FirmwareState::Missing;
                                self.progress = 0.0;
                                self.toast("Operación cancelada");
                            }
                        });
                    });
                } else {
                    ui.checkbox(
                        &mut self.eula_accepted,
                        RichText::new("Acepto la licencia de Microsoft")
                            .size(11.5)
                            .color(p.text),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let primary = egui::Button::new(
                            RichText::new("Descargar y activar")
                                .size(12.5)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(ACCENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(9));
                        if ui.add_enabled(self.eula_accepted, primary).clicked() {
                            self.start_download();
                        }

                        let secondary =
                            egui::Button::new(RichText::new("Archivo local").size(12.0).color(p.text))
                                .fill(p.surface2)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(9));
                        if ui.add(secondary).clicked() {
                            self.pick_local_firmware();
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Solo cámara").size(11.0).color(p.muted),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            self.show_firmware_modal = false;
                            self.firmware = FirmwareState::Missing;
                            self.toast("Modo solo cámara · podés cargar el firmware cuando quieras");
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("No volver a preguntar")
                                        .size(11.0)
                                        .color(p.muted),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            self.skip_firmware_prompt = true;
                            self.save_settings();
                            self.show_firmware_modal = false;
                            self.firmware = FirmwareState::Missing;
                            self.toast("Aviso desactivado · podés reactivarlo en Ajustes → Firmware");
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Si el firmware ya está cacheado, se sube automáticamente en cada init; \
                             este aviso solo aparece cuando falta o falla la carga.",
                        )
                        .size(10.0)
                        .color(p.muted),
                    );

                    if let FirmwareState::Error(e) = &self.firmware {
                        ui.add_space(6.0);
                        ui.label(RichText::new(e).size(11.0).color(ERROR));
                    }
                }
            });
    }

    fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let p = self.p();
        let mut open = true;
        egui::Window::new("Ajustes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                Frame::NONE
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(22, 20)),
            )
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(
                    RichText::new("Apariencia")
                        .font(serif(16.0))
                        .color(p.text),
                );
                if ui.checkbox(&mut self.dark, "Tema oscuro").changed() {
                    apply_style(ctx, self.dark);
                    self.save_settings();
                }
                ui.add_space(8.0);
                if ui
                    .checkbox(&mut self.demo, "Modo demo (patrón de prueba)")
                    .changed()
                {
                    self.save_settings();
                }
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Imagen")
                        .font(serif(16.0))
                        .color(p.text),
                );
                ui.label(
                    RichText::new("Calidad del debayer (Bayer → RGB)")
                        .size(11.0)
                        .color(p.muted),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for quality in [
                        VideoQuality::Auto,
                        VideoQuality::Fast,
                        VideoQuality::Balanced,
                        VideoQuality::Sharp,
                    ] {
                        let selected = self.quality == quality;
                        let text = RichText::new(quality_label(quality))
                            .size(10.5)
                            .color(if selected { ACCENT_DARK } else { p.muted });
                        let btn = egui::Button::new(text)
                            .fill(if selected {
                                ACCENT.gamma_multiply(0.14)
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                        if ui.add(btn).clicked() {
                            self.set_daemon_quality(quality);
                        }
                    }
                });
                ui.label(
                    RichText::new(
                        "Auto mide tu CPU al arrancar y elige VNG, PPG o bilinear \
                         para mantener 30 fps. No usa GPU ni IA.",
                    )
                    .size(10.0)
                    .color(p.muted),
                );
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Firmware")
                        .font(serif(16.0))
                        .color(p.text),
                );
                ui.label(
                    RichText::new(match &self.firmware {
                        FirmwareState::Loaded => "Cargado",
                        FirmwareState::Missing => "No cargado",
                        FirmwareState::NoDevice => "Sin Kinect",
                        FirmwareState::Downloading => "Descargando",
                        FirmwareState::Uploading => "Subiendo",
                        FirmwareState::WaitingReconnect => "Reconectando…",
                        FirmwareState::Error(_) => "Error",
                    })
                    .size(11.0)
                    .color(p.muted),
                );
                if !matches!(
                    self.firmware,
                    FirmwareState::Loaded | FirmwareState::WaitingReconnect
                ) && ui.button("Cargar firmware").clicked()
                {
                    self.show_firmware_modal = true;
                    self.show_settings = false;
                }
                if ui
                    .checkbox(
                        &mut self.skip_firmware_prompt,
                        "No mostrar el aviso de firmware",
                    )
                    .changed()
                {
                    self.save_settings();
                }
                ui.label(
                    RichText::new(
                        "El UAC cacheado se sube solo al conectar el Kinect; \
                         esto solo oculta el diálogo de descarga.",
                    )
                    .size(10.0)
                    .color(p.muted),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("kinectd · {}", env!("CARGO_PKG_VERSION")))
                        .size(10.0)
                        .color(p.muted),
                );
            });
        if !open {
            self.show_settings = false;
        }
    }

    fn toast_layer(&mut self, ctx: &egui::Context) {
        let Some((text, until)) = &self.toast else {
            return;
        };
        if Instant::now() > *until {
            self.toast = None;
            return;
        }
        let p = self.p();
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::CENTER_TOP, vec2(0.0, 78.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).size(11.5).color(p.text));
                    });
            });
    }
}

impl Drop for KinectApp {
    fn drop(&mut self) {
        self.capture_stop.store(true, Ordering::SeqCst);
    }
}

impl eframe::App for KinectApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Ok(mut slot) = self.latest_frame.lock() {
            if let Some(rgb) = slot.take() {
                let image = egui::ColorImage::from_rgb(
                    [kinectd_video::WIDTH, kinectd_video::HEIGHT],
                    &rgb,
                );
                if let Some(tex) = &mut self.preview {
                    tex.set(image, egui::TextureOptions::LINEAR);
                } else {
                    self.preview = Some(ctx.load_texture(
                        "camera",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                self.real_camera = true;
                self.demo = false;
            }
        }
        let now = Instant::now();
        self.last_update = now;
        self.fps = 30.0;
        let t = ctx.input(|i| i.time) as f32;
        self.mic_level = if matches!(self.firmware, FirmwareState::Loaded) {
            ((t * 4.2).sin() * 0.5 + 0.5).clamp(0.0, 1.0) * 0.8 + 0.1
        } else {
            0.0
        };

        if !matches!(
            self.firmware,
            FirmwareState::Downloading
                | FirmwareState::Uploading
                | FirmwareState::WaitingReconnect
        ) && self.last_fw_check.elapsed() >= Duration::from_secs(2)
        {
            self.last_fw_check = now;
            let detected = detect_firmware_state();
            if detected != self.firmware {
                if matches!(detected, FirmwareState::Loaded) {
                    self.show_firmware_modal = false;
                }
                let became_missing = matches!(detected, FirmwareState::Missing)
                    && matches!(self.firmware, FirmwareState::NoDevice | FirmwareState::Loaded);
                self.firmware = detected;
                if became_missing {
                    // Reinicio/reconexión: inyectar UAC cacheado automáticamente (silent).
                    self.start_auto_firmware();
                }
            }
        }

        while let Ok(event) = self.firmware_rx.try_recv() {
            match event {
                FirmwareEvent::Progress { progress, phase } => {
                    self.progress = progress;
                    self.firmware_phase = phase;
                    self.firmware = if progress >= 0.94 {
                        FirmwareState::WaitingReconnect
                    } else if progress < 0.70 {
                        FirmwareState::Downloading
                    } else {
                        FirmwareState::Uploading
                    };
                }
                FirmwareEvent::Done => {
                    self.progress = 1.0;
                    self.firmware = FirmwareState::Loaded;
                    self.show_firmware_modal = false;
                    self.reconnect_until = None;
                    self.motor_state = MotorState::Idle;
                    self.toast("Firmware 1.2.709.0 cargado. Motor y micrófono listos.");
                }
                FirmwareEvent::Error(err) => {
                    self.firmware = FirmwareState::Error(err.clone());
                    self.toast(err);
                }
            }
        }

        while let Ok(event) = self.motor_rx.try_recv() {
            match event {
                MotorEvent::Done => {
                    self.motor_pending = self.motor_pending.saturating_sub(1);
                    if self.motor_pending == 0 && self.motor_state == MotorState::Applying {
                        self.motor_state = MotorState::Idle;
                    }
                }
                MotorEvent::Error(message) => {
                    self.motor_pending = 0;
                    self.motor_state = MotorState::WaitingReconnect;
                    self.reconnect_until = Some(now + Duration::from_secs(2));
                    self.toast(message);
                }
            }
        }

        if let Some(at) = self.motor_change_at {
            if at.elapsed() >= Duration::from_millis(250) {
                self.motor_change_at = None;
                let mut sent = 0u32;
                if (self.tilt as f64 - self.sent_tilt).abs() > 0.1 {
                    let _ = self.motor_tx.send(MotorCommand::Tilt(self.tilt as f64));
                    self.sent_tilt = self.tilt as f64;
                    sent += 1;
                }
                let led = usb_led(self.led);
                if led != self.sent_led {
                    let _ = self.motor_tx.send(MotorCommand::Led(led));
                    self.sent_led = led;
                    sent += 1;
                }
                if sent > 0 {
                    self.motor_state = MotorState::Applying;
                    self.motor_pending += sent;
                }
            }
        }

        if self.motor_state == MotorState::WaitingReconnect
            && !matches!(self.firmware, FirmwareState::WaitingReconnect)
        {
            if let Some(until) = self.reconnect_until {
                if now >= until {
                    self.motor_state = MotorState::Idle;
                    self.reconnect_until = None;
                }
            }
        }

        self.camera_ui(ui);

        if self.show_firmware_modal {
            let screen = ctx.input(|i| i.viewport_rect());
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::unique("firmware_dim"),
            ))
            .rect_filled(
                screen,
                CornerRadius::same(0),
                Color32::from_rgba_unmultiplied(30, 28, 24, if self.dark { 150 } else { 60 }),
            );
        }

        self.firmware_modal(&ctx);
        self.settings_modal(&ctx);
        self.toast_layer(&ctx);

        let wait = if matches!(
            self.firmware,
            FirmwareState::Downloading
                | FirmwareState::Uploading
                | FirmwareState::WaitingReconnect
        ) || matches!(self.motor_state, MotorState::Pending | MotorState::Applying)
            || self.recording
        {
            33
        } else {
            100
        };
        ctx.request_repaint_after(Duration::from_millis(wait));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let p = self.p();
        [
            p.bg.r() as f32 / 255.0,
            p.bg.g() as f32 / 255.0,
            p.bg.b() as f32 / 255.0,
            1.0,
        ]
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "dejavu-serif".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../../assets/fonts/DejaVuSerif.ttf"
        ))),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(SERIF)),
        vec!["dejavu-serif".to_owned()],
    );
    ctx.set_fonts(fonts);
}

fn serif(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(SERIF)))
}

fn glass_frame(_p: Palette, dark: bool) -> Frame {
    let fill = if dark {
        Color32::from_rgba_unmultiplied(38, 36, 31, 190)
    } else {
        Color32::from_rgba_unmultiplied(251, 249, 244, 200)
    };
    let border = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 150)
    };
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 9))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 110 } else { 38 }),
        })
}

fn logo(ui: &mut egui::Ui, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
    let c = rect.center();
    ui.painter().circle_filled(c, 14.0, ACCENT);
    ui.painter().circle_filled(c, 5.0, p.surface);
    ui.painter()
        .circle_stroke(c, 14.0, Stroke::new(1.0, ACCENT_DARK.gamma_multiply(0.35)));
}

fn warning_icon(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
    let c = rect.center();
    let pts = vec![
        pos2(c.x, rect.top() + 2.0),
        pos2(rect.right() - 2.0, rect.bottom() - 3.0),
        pos2(rect.left() + 2.0, rect.bottom() - 3.0),
    ];
    ui.painter().add(egui::Shape::convex_polygon(
        pts,
        color.gamma_multiply(0.13),
        Stroke::new(1.4, color),
    ));
    ui.painter().line_segment(
        [pos2(c.x, c.y - 5.0), pos2(c.x, c.y + 3.0)],
        Stroke::new(1.8, color),
    );
    ui.painter()
        .circle_filled(pos2(c.x, c.y + 7.0), 1.3, color);
}

fn mic_icon(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
    let c = rect.center();
    ui.painter().rect_stroke(
        Rect::from_center_size(pos2(c.x, c.y - 3.0), vec2(7.0, 10.0)),
        CornerRadius::same(3),
        Stroke::new(1.5, color),
        StrokeKind::Middle,
    );
    ui.painter().line_segment(
        [pos2(c.x, c.y + 2.0), pos2(c.x, c.y + 6.0)],
        Stroke::new(1.5, color),
    );
    ui.painter().line_segment(
        [pos2(c.x - 4.0, c.y + 6.0), pos2(c.x + 4.0, c.y + 6.0)],
        Stroke::new(1.5, color),
    );
}

fn level_bars(ui: &mut egui::Ui, level: f32, color: Color32) {
    for i in 0..5 {
        let factor = (i as f32 * 1.3 + 0.4).sin().abs();
        let h = 4.0 + 12.0 * (level * (0.45 + 0.55 * factor)).clamp(0.0, 1.0);
        let (rect, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
        let bar = Rect::from_min_size(pos2(rect.left(), rect.bottom() - h), vec2(3.0, h));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), color.gamma_multiply(0.85));
    }
}

fn toggle_switch(ui: &mut egui::Ui, on: &mut bool, p: Palette) -> egui::Response {
    let desired = vec2(38.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let how_on = ui.ctx().animate_bool(response.id, *on);
    let bg = if *on { ACCENT } else { p.border };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), how_on);
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 7.0, p.surface);
    response
}

fn build_style(ctx: &egui::Context, dark: bool) -> egui::Style {
    let p = palette(dark);
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut style = (*ctx.style_of(theme)).clone();
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.dark_mode = dark;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.faint_bg_color = p.surface2;
    v.extreme_bg_color = if dark {
        Color32::from_rgb(24, 23, 20)
    } else {
        Color32::from_rgb(236, 231, 221)
    };
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.bg_fill = p.surface2;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.corner_radius = CornerRadius::same(9);
    v.widgets.hovered.bg_fill = if dark {
        Color32::from_rgb(58, 54, 48)
    } else {
        Color32::from_rgb(232, 226, 215)
    };
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.corner_radius = CornerRadius::same(9);
    v.widgets.active.bg_fill = ACCENT_DARK;
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(9);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    style.visuals = v;
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(10.0, 6.0);
    style.text_styles = [
        (egui::TextStyle::Heading, serif(21.0)),
        (egui::TextStyle::Body, FontId::proportional(13.5)),
        (egui::TextStyle::Button, FontId::proportional(12.5)),
        (egui::TextStyle::Small, FontId::proportional(10.5)),
        (egui::TextStyle::Monospace, FontId::monospace(11.0)),
    ]
    .into();
    style
}

fn apply_style(ctx: &egui::Context, dark: bool) {
    for is_dark in [true, false] {
        let theme = if is_dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        ctx.set_style_of(theme, std::sync::Arc::new(build_style(ctx, is_dark)));
    }
    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
}

fn make_test_pattern(ctx: &egui::Context) -> egui::TextureHandle {
    const W: usize = 640;
    const H: usize = 480;
    let mut pixels = Vec::with_capacity(W * H * 3);
    let cx = W as f32 / 2.0;
    let cy = H as f32 / 2.0;
    for y in 0..H {
        for x in 0..W {
            let fx = x as f32;
            let fy = y as f32;
            let t = fy / H as f32;
            let vignette =
                1.0 - 0.42 * (((fx - cx) / cx).powi(2) + ((fy - cy) / cy).powi(2)).sqrt();
            let mut r = ((19.0 + 12.0 * t) * vignette).clamp(0.0, 255.0) as u8;
            let mut g = ((16.0 + 10.0 * t) * vignette).clamp(0.0, 255.0) as u8;
            let mut b = ((13.0 + 8.0 * t) * vignette).clamp(0.0, 255.0) as u8;

            if x % 40 == 0 || y % 40 == 0 {
                r = r.saturating_add(9);
                g = g.saturating_add(8);
                b = b.saturating_add(7);
            }
            if x % 160 == 0 || y % 160 == 0 {
                r = r.saturating_add(7);
                g = g.saturating_add(6);
                b = b.saturating_add(5);
            }

            let dx = fx - cx;
            let dy = fy - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if (dist - 108.0).abs() < 1.3 || (dist - 150.0).abs() < 1.0 {
                r = 217;
                g = 119;
                b = 87;
            }
            if (dist - 150.0).abs() < 1.0 && ((x / 10 + y / 10) % 2 == 0) {
                r = 120;
                g = 70;
                b = 52;
            }

            let bracket = 26usize;
            if (x < bracket || x > W - bracket) && (y < bracket || y > H - bracket) {
                let edge_x = x < bracket || x > W - bracket;
                let edge_y = y < bracket || y > H - bracket;
                if (edge_x && (y % 6 < 2)) || (edge_y && (x % 6 < 2)) {
                    r = 217;
                    g = 119;
                    b = 87;
                }
            }

            if (x as i32 - 320).abs() < 1 || (y as i32 - 240).abs() < 1 {
                r = 244;
                g = 241;
                b = 234;
            }

            pixels.push(r);
            pixels.push(g);
            pixels.push(b);
        }
    }
    let image = egui::ColorImage::from_rgb([W, H], &pixels);
    ctx.load_texture("demo_preview", image, egui::TextureOptions::LINEAR)
}

fn detect_firmware_state() -> FirmwareState {
    let mut runtime = false;
    let mut bootloader = false;
    if let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") {
        for entry in entries.flatten() {
            let path = entry.path();
            let vid = std::fs::read_to_string(path.join("idVendor"))
                .unwrap_or_default();
            if vid.trim() != "045e" {
                continue;
            }
            let pid = std::fs::read_to_string(path.join("idProduct"))
                .unwrap_or_default();
            match pid.trim() {
                "02bb" | "02c3" => runtime = true,
                "02ad" | "02be" => bootloader = true,
                _ => {}
            }
        }
    }
    if runtime {
        FirmwareState::Loaded
    } else if bootloader {
        FirmwareState::Missing
    } else {
        FirmwareState::NoDevice
    }
}

fn start_motor_worker() -> (Sender<MotorCommand>, Receiver<MotorEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut motor: Option<Motor> = None;
        while let Ok(command) = cmd_rx.recv() {
            if motor.is_none() {
                match Motor::open() {
                    Ok(handle) => motor = Some(handle),
                    Err(err) => {
                        let _ = event_tx.send(MotorEvent::Error(format!(
                            "No pude abrir el motor: {err}"
                        )));
                        continue;
                    }
                }
            }
            let result: Result<f64, String> = match command {
                MotorCommand::Tilt(angle) => motor
                    .as_mut()
                    .unwrap()
                    .tilt_and_wait(angle, Duration::from_secs(6))
                    .map_err(|e| e.to_string()),
                MotorCommand::Led(led) => motor
                    .as_mut()
                    .unwrap()
                    .set_led(led)
                    .map(|_| 0.0)
                    .map_err(|e| e.to_string()),
            };
            match result {
                Ok(_) => {
                    let _ = event_tx.send(MotorEvent::Done);
                }
                Err(err) => {
                    motor = None;
                    let _ = event_tx.send(MotorEvent::Error(format!("Motor: {err}")));
                }
            }
        }
    });
    (cmd_tx, event_rx)
}

fn start_preview_thread(
    ctx: egui::Context,
    slot: Arc<Mutex<Option<Vec<u8>>>>,
    stop: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut announced = false;
        let mut yuyv = vec![0u8; kinectd_video::YUYV_SIZE];
        let mut rgb = vec![0u8; kinectd_video::RGB_SIZE];
        while !stop.load(Ordering::SeqCst) {
            let path = match preview_path() {
                Ok(path) => path,
                Err(err) => {
                    if !announced {
                        eprintln!("kinectd-gui: {err}");
                        announced = true;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            match UnixStream::connect(&path) {
                Ok(mut stream) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    if !announced {
                        eprintln!("kinectd-gui: preview conectado en {}", path.display());
                        announced = true;
                    }
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match stream.read_exact(&mut yuyv) {
                            Ok(()) => {
                                kinectd_video::yuyv_to_rgb(&yuyv, &mut rgb);
                                if let Ok(mut guard) = slot.lock() {
                                    *guard = Some(rgb.clone());
                                }
                                ctx.request_repaint();
                            }
                            Err(_) => break,
                        }
                    }
                }
                Err(err) => {
                    if !announced {
                        eprintln!(
                            "kinectd-gui: esperando preview en {}: {err}",
                            path.display()
                        );
                        announced = true;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn control_path() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| "XDG_RUNTIME_DIR no está definido".to_owned())?;
    Ok(PathBuf::from(runtime).join("kinectd/control.sock"))
}

fn preview_path() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| "XDG_RUNTIME_DIR no está definido".to_owned())?;
    Ok(PathBuf::from(runtime).join("kinectd/preview.sock"))
}

/// Prepara el firmware desde un archivo elegido por el usuario:
/// - `KinectRuntime-v1.8-Setup.exe`: verifica SHA-256 y extrae el UAC.
/// - `UAC-1.2.709.0.bin` u otra imagen UAC: valida header y SHA-256.
/// En ambos casos lo cachea en `~/.local/share/kinectd/firmware/`.
fn prepare_local_firmware<F>(path: &Path, mut progress: F) -> Result<kinectd_firmware::FirmwareImage, String>
where
    F: FnMut(f32, String),
{
    let is_installer = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("exe"));
    let image = if is_installer {
        progress(0.15, "Verificando instalador local…".to_owned());
        kinectd_firmware::install_from_installer(path, |event| {
            use kinectd_firmware::InstallEvent;
            let (p, phase) = match event {
                InstallEvent::Downloading { .. } => (0.2, "Verificando instalador…".to_owned()),
                InstallEvent::VerifyingInstaller => (0.25, "Verificando instalador…".to_owned()),
                InstallEvent::Extracting => (0.45, "Extrayendo UACFirmware…".to_owned()),
                InstallEvent::VerifyingFirmware => (0.62, "Verificando firmware…".to_owned()),
                InstallEvent::Done => (0.70, "Firmware listo".to_owned()),
            };
            progress(p, phase);
        })?
    } else {
        progress(0.45, "Validando imagen UAC…".to_owned());
        let image = kinectd_firmware::load(path)?;
        kinectd_firmware::cache_firmware(&image)?
    };
    progress(0.70, "Firmware listo".to_owned());
    Ok(image)
}

fn upload_firmware_image(image: kinectd_firmware::FirmwareImage, tx: Sender<FirmwareEvent>) {
    let _ = tx.send(FirmwareEvent::Progress {
        progress: 0.72,
        phase: "Subiendo al Kinect…".to_owned(),
    });
    let result = kinectd_firmware::upload(&image, |event| {
        use kinectd_firmware::UploadEvent;
        let (progress, phase) = match event {
            UploadEvent::Validated => (0.72, "Firmware validado".to_owned()),
            UploadEvent::Uploading { sent, total } => (
                0.72 + 0.22 * (sent as f32 / total.max(1) as f32),
                "Subiendo al Kinect…".to_owned(),
            ),
            UploadEvent::Launching => (0.95, "Iniciando firmware…".to_owned()),
            UploadEvent::WaitingRuntime => {
                (0.96, "Esperando a que el Kinect vuelva…".to_owned())
            }
            UploadEvent::Done => (1.0, "Firmware cargado".to_owned()),
        };
        let _ = tx.send(FirmwareEvent::Progress { progress, phase });
    });
    match result {
        Ok(()) => {
            let _ = tx.send(FirmwareEvent::Done);
        }
        Err(err) => {
            let _ = tx.send(FirmwareEvent::Error(err));
        }
    }
}

/// Icono embebido del paquete (packaging/kinectd.png) para la ventana nativa.
fn app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../../../packaging/kinectd.png")).ok()?;
    let rgba = img.to_rgba8();
    Some(egui::IconData {
        rgba: rgba.as_raw().clone(),
        width: rgba.width(),
        height: rgba.height(),
    })
}

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([960.0, 640.0])
        .with_title("kinectd");
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "kinectd",
        options,
        Box::new(|cc| Ok(Box::new(KinectApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_a_valid_rgba_png() {
        let icon = app_icon().expect("no pude decodificar el icono embebido");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn local_uac_is_validated_and_cached() {
        let path = kinectd_firmware::default_paths()
            .into_iter()
            .find(|p| p.is_file());
        let Some(path) = path else { return };
        let mut phases = Vec::new();
        let image = prepare_local_firmware(&path, |_, phase| phases.push(phase))
            .expect("no pude preparar el UAC local");
        assert_eq!(image.data.len(), kinectd_firmware::FW_SIZE);
        assert!(!phases.is_empty());
    }
}
