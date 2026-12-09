//! Calidad del debayer Bayer → RGB.
//!
//! El Kinect entrega Bayer GRBG. libfreenect lo convierte con un bilinear
//! simple; acá ofrecemos VNG/PPG (más nitidez) y un bilinear rápido como
//! fallback. `Auto` mide el CPU al arrancar y elige lo mejor que entre en
//! 30 fps, sin GPU, sin IA y sin asumir un hardware puntual.

use std::time::Instant;

use demosaic::{demosaic, Algorithm, CfaPattern};

use crate::{BAYER_SIZE, HEIGHT, RGB_SIZE, WIDTH};

/// Presupuesto para el demosaic + conversión a RGB. El frame a 30 fps
/// tiene 33,3 ms; dejamos margen para YUYV, v4l2 y USB.
const BUDGET_MS: f64 = 25.0;
const BENCH_RUNS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Quality {
    Auto = 0,
    Fast = 1,
    Balanced = 2,
    Sharp = 3,
}

impl Quality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Sharp => "sharp",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "fast" => Some(Self::Fast),
            "balanced" => Some(Self::Balanced),
            "sharp" => Some(Self::Sharp),
            _ => None,
        }
    }

    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Auto),
            1 => Some(Self::Fast),
            2 => Some(Self::Balanced),
            3 => Some(Self::Sharp),
            _ => None,
        }
    }

    pub fn effective(self) -> Option<EffectiveQuality> {
        match self {
            Self::Auto => None,
            Self::Fast => Some(EffectiveQuality::Fast),
            Self::Balanced => Some(EffectiveQuality::Balanced),
            Self::Sharp => Some(EffectiveQuality::Sharp),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EffectiveQuality {
    Fast = 1,
    Balanced = 2,
    Sharp = 3,
}

impl EffectiveQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Sharp => "sharp",
        }
    }

    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Fast),
            2 => Some(Self::Balanced),
            3 => Some(Self::Sharp),
            _ => None,
        }
    }

    fn algorithm(self) -> Algorithm {
        match self {
            Self::Fast => Algorithm::Bilinear,
            Self::Balanced => Algorithm::Ppg,
            Self::Sharp => Algorithm::Vng,
        }
    }
}

/// Resultado del benchmark de arranque. Los tiempos son solo del
/// demosaic + conversión planar→RGB, en milisegundos.
#[derive(Clone, Copy, Debug)]
pub struct QualityBenchmark {
    pub chosen: EffectiveQuality,
    pub fast_ms: f64,
    pub balanced_ms: f64,
    pub sharp_ms: f64,
}

/// Buffers reutilizados para no reservar memoria en cada frame.
pub struct Demosaicer {
    input: Vec<f32>,
    output: Vec<f32>,
    cfa: CfaPattern,
}

impl Demosaicer {
    pub fn new() -> Self {
        Self {
            input: vec![0.0; BAYER_SIZE],
            output: vec![0.0; RGB_SIZE],
            cfa: CfaPattern::bayer_grbg(),
        }
    }

    /// Convierte un frame Bayer GRBG de 640×480 a RGB24.
    ///
    /// Si el algoritmo elegido falla, cae a bilinear para no cortar el
    /// stream. `Fast` usa una implementación propia en u8, pensada para
    /// CPUs muy lentas.
    pub fn process(&mut self, bayer: &[u8], quality: EffectiveQuality, rgb: &mut [u8]) {
        assert!(bayer.len() >= BAYER_SIZE);
        assert_eq!(rgb.len(), RGB_SIZE);

        if quality == EffectiveQuality::Fast {
            bayer_bilinear_rgb(bayer, rgb);
            return;
        }

        for (dst, &src) in self.input.iter_mut().zip(bayer.iter()) {
            *dst = src as f32 * (1.0 / 255.0);
        }

        if demosaic(
            &self.input,
            WIDTH,
            HEIGHT,
            &self.cfa,
            quality.algorithm(),
            &mut self.output,
        )
        .is_err()
        {
            bayer_bilinear_rgb(bayer, rgb);
            return;
        }

        let n = BAYER_SIZE;
        for i in 0..n {
            rgb[i * 3] = to_u8(self.output[i]);
            rgb[i * 3 + 1] = to_u8(self.output[n + i]);
            rgb[i * 3 + 2] = to_u8(self.output[n * 2 + i]);
        }
    }
}

#[inline]
fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Bilinear rápido sobre u8. Es el fallback para CPUs que no llegan ni a
/// PPG; mantiene el mismo patrón GRBG y un costo muy bajo.
fn bayer_bilinear_rgb(bayer: &[u8], rgb: &mut [u8]) {
    let at = |x: isize, y: isize| -> u32 {
        let x = x.clamp(0, WIDTH as isize - 1) as usize;
        let y = y.clamp(0, HEIGHT as isize - 1) as usize;
        bayer[y * WIDTH + x] as u32
    };

    for y in 0..HEIGHT {
        let yi = y as isize;
        for x in 0..WIDTH {
            let xi = x as isize;
            let center = bayer[y * WIDTH + x] as u32;
            let (r, g, b) = if y & 1 == 0 {
                if x & 1 == 0 {
                    // Verde en fila par: R horizontal, B vertical.
                    (
                        (at(xi - 1, yi) + at(xi + 1, yi)) / 2,
                        center,
                        (at(xi, yi - 1) + at(xi, yi + 1)) / 2,
                    )
                } else {
                    // Rojo: G en cruz, B en diagonales.
                    let g = (at(xi - 1, yi) + at(xi + 1, yi) + at(xi, yi - 1) + at(xi, yi + 1)) / 4;
                    let b = (at(xi - 1, yi - 1)
                        + at(xi + 1, yi - 1)
                        + at(xi - 1, yi + 1)
                        + at(xi + 1, yi + 1))
                        / 4;
                    (center, g, b)
                }
            } else if x & 1 == 0 {
                // Azul: G en cruz, R en diagonales.
                let g = (at(xi - 1, yi) + at(xi + 1, yi) + at(xi, yi - 1) + at(xi, yi + 1)) / 4;
                let r = (at(xi - 1, yi - 1)
                    + at(xi + 1, yi - 1)
                    + at(xi - 1, yi + 1)
                    + at(xi + 1, yi + 1))
                    / 4;
                (r, g, center)
            } else {
                // Verde en fila impar: R vertical, B horizontal.
                (
                    (at(xi, yi - 1) + at(xi, yi + 1)) / 2,
                    center,
                    (at(xi - 1, yi) + at(xi + 1, yi)) / 2,
                )
            };

            let out = (y * WIDTH + x) * 3;
            rgb[out] = r as u8;
            rgb[out + 1] = g as u8;
            rgb[out + 2] = b as u8;
        }
    }
}

/// Elige la mejor calidad que entre en el presupuesto. Si ni PPG entra,
/// cae al bilinear propio. Es una función pura para poder probar el
/// fallback sin depender de la velocidad de la máquina.
fn choose_quality(sharp_ms: f64, balanced_ms: f64) -> EffectiveQuality {
    if sharp_ms <= BUDGET_MS {
        EffectiveQuality::Sharp
    } else if balanced_ms <= BUDGET_MS {
        EffectiveQuality::Balanced
    } else {
        EffectiveQuality::Fast
    }
}

/// Mide VNG/PPG/bilinear con un patrón sintético con bordes y elige el
/// algoritmo de mayor calidad que entre en el presupuesto. En una CPU
/// lenta cae a PPG o al bilinear propio; nunca deja el stream sin salida.
pub fn benchmark_quality() -> QualityBenchmark {
    let mut demosaicer = Demosaicer::new();
    let mut bayer = vec![0u8; BAYER_SIZE];
    let mut rgb = vec![0u8; RGB_SIZE];

    // Rampa + bloques de alto contraste: castiga los algoritmos con
    // bordes duros, que es donde VNG/PPG se lucen y donde más cuestan.
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let block = ((x / 16 + y / 16) & 1) as u8;
            let ramp = ((x * 3 + y * 5) & 0xff) as u8;
            bayer[y * WIDTH + x] = if block == 0 { ramp } else { 255 - ramp };
        }
    }

    let mut measure = |quality: EffectiveQuality, demosaicer: &mut Demosaicer| -> f64 {
        demosaicer.process(&bayer, quality, &mut rgb);
        let start = Instant::now();
        for _ in 0..BENCH_RUNS {
            demosaicer.process(&bayer, quality, &mut rgb);
        }
        start.elapsed().as_secs_f64() * 1000.0 / BENCH_RUNS as f64
    };

    let sharp_ms = measure(EffectiveQuality::Sharp, &mut demosaicer);
    let balanced_ms = measure(EffectiveQuality::Balanced, &mut demosaicer);
    let fast_ms = measure(EffectiveQuality::Fast, &mut demosaicer);

    let chosen = choose_quality(sharp_ms, balanced_ms);

    QualityBenchmark {
        chosen,
        fast_ms,
        balanced_ms,
        sharp_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_bayer(r: u8, g: u8, b: u8) -> Vec<u8> {
        let mut bayer = vec![0u8; BAYER_SIZE];
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                bayer[y * WIDTH + x] = if y & 1 == 0 {
                    if x & 1 == 0 { g } else { r }
                } else if x & 1 == 0 {
                    b
                } else {
                    g
                };
            }
        }
        bayer
    }

    fn assert_colors(quality: EffectiveQuality, tolerance: u8) {
        let (r, g, b) = (180u8, 120u8, 60u8);
        let bayer = constant_bayer(r, g, b);
        let mut demosaicer = Demosaicer::new();
        let mut rgb = vec![0u8; RGB_SIZE];
        demosaicer.process(&bayer, quality, &mut rgb);

        for y in (10..HEIGHT - 10).step_by(37) {
            for x in (10..WIDTH - 10).step_by(41) {
                let i = (y * WIDTH + x) * 3;
                assert!(
                    rgb[i].abs_diff(r) <= tolerance
                        && rgb[i + 1].abs_diff(g) <= tolerance
                        && rgb[i + 2].abs_diff(b) <= tolerance,
                    "{:?} en ({x},{y}): {:?} != {:?}",
                    quality,
                    &rgb[i..i + 3],
                    [r, g, b]
                );
            }
        }
    }

    #[test]
    fn fast_preserves_grbg_colors() {
        assert_colors(EffectiveQuality::Fast, 0);
    }

    #[test]
    fn balanced_preserves_grbg_colors() {
        assert_colors(EffectiveQuality::Balanced, 3);
    }

    #[test]
    fn sharp_preserves_grbg_colors() {
        assert_colors(EffectiveQuality::Sharp, 3);
    }

    #[test]
    fn auto_falls_back_on_slow_cpu() {
        assert_eq!(choose_quality(10.0, 5.0), EffectiveQuality::Sharp);
        assert_eq!(choose_quality(30.0, 5.0), EffectiveQuality::Balanced);
        assert_eq!(choose_quality(30.0, 30.0), EffectiveQuality::Fast);
        assert_eq!(choose_quality(25.0, 10.0), EffectiveQuality::Sharp);
    }

    #[test]
    fn quality_names_roundtrip() {
        for quality in [
            Quality::Auto,
            Quality::Fast,
            Quality::Balanced,
            Quality::Sharp,
        ] {
            assert_eq!(Quality::from_str(quality.as_str()), Some(quality));
            assert_eq!(Quality::from_u8(quality as u8), Some(quality));
        }
    }
}
