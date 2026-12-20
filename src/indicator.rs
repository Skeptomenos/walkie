use crate::{Language, label, rgb};
use rune::{Color, Cx, El, Tx, col, row};
use std::time::Duration;

pub const EXIT: Duration = Duration::from_millis(220);
pub const SIZE: (f32, f32) = (300., 28.);
const COLUMNS: i32 = 43;
const PITCH: f32 = 3.;
const WIDTH: f32 = 162.;

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Self::Matrix => "Punktmatrix",
            Self::Lab => "Audio-Labor",
            Self::Wave => "Rote Welle",
        }
    }

    pub fn width(self) -> f32 {
        match self {
            Self::Lab => 208.,
            Self::Matrix => WIDTH,
            Self::Wave => 127.,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Style {
    #[default]
    Matrix,
    Lab,
    Wave,
}

impl Style {
    fn path() -> std::io::Result<std::path::PathBuf> {
        Ok(std::env::home_dir()
            .ok_or_else(|| std::io::Error::other("HOME"))?
            .join("Library/Application Support/Walkie/indicator"))
    }

    pub fn load() -> Self {
        match Self::path().and_then(std::fs::read_to_string).as_deref() {
            Ok("lab") => Self::Lab,
            Ok("wave") => Self::Wave,
            _ => Self::Matrix,
        }
    }

    pub fn save(self) -> std::io::Result<()> {
        if cfg!(test) || std::env::args().skip(1).any(|a| a.starts_with("--")) {
            return Ok(());
        }
        let path = Self::path()?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(
            path,
            match self {
                Self::Lab => "lab",
                Self::Wave => "wave",
                Self::Matrix => "matrix",
            },
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    #[default]
    Off,
    Recording,
    Processing,
    Closing,
    Notice(&'static str),
}

#[derive(Default)]
pub struct Indicator {
    pub docked: bool,
    pub style: Style,
    peaks: [u16; 32],
    usb: bool,
    mode: Mode,
    lang: Language,
    previous: Option<f64>,
    age: f32,
    phase: f32,
    open: f32,
    target: f32,
    amplitude: f32,
    history: [f32; 18],
    fraction: f32,
}

impl Indicator {
    pub fn set(&mut self, mode: Mode, lang: Language) {
        if mode == Mode::Recording {
            // Reverse an in-flight close from its current width.
            let open = if self.mode == Mode::Closing {
                self.open
            } else {
                0.
            };
            *self = Self {
                open,
                style: self.style,
                docked: self.docked,
                ..Default::default()
            };
        }
        self.lang = lang;
        self.mode = mode;
        self.age = 0.;
        self.target = 0.;
    }

    pub fn close(&mut self) {
        self.set(Mode::Closing, self.lang);
    }

    pub fn peak(&mut self, peak: u16) {
        self.usb = true;
        self.peaks.rotate_left(1);
        self.peaks[31] = peak;
        // The EP sends one peak per 34 ms. A quiet voice should still be legible.
        let db = 20. * (f32::from(peak.max(1)) / 32768.).log10();
        self.target = ((db + 66.) / 48.).clamp(0., 1.);
    }

    fn advance(&mut self, dt: f32) {
        self.age += dt;
        self.phase += dt * 8.;
        let speed = if self.mode == Mode::Closing {
            -1. / 0.22
        } else {
            1. / 0.27
        };
        self.open = (self.open + dt * speed).clamp(0., 1.);
        if self.mode == Mode::Closing && self.open == 0. {
            self.mode = Mode::Off;
        }
        let tau = if self.target > self.amplitude {
            0.026
        } else {
            0.10
        };
        self.amplitude += (self.target - self.amplitude) * (1. - (-dt / tau).exp());
        // A short delay from the centre to the ends makes each syllable travel
        // outwards. Interpolate between samples even on high-refresh displays.
        self.fraction += dt * 60.;
        while self.fraction >= 1. {
            self.history.rotate_right(1);
            self.history[0] = self.amplitude;
            self.fraction -= 1.;
        }
    }

    fn traces(&self, x: f32, reduced: bool) -> (f32, f32) {
        if reduced {
            return (0., 0.);
        }
        let delay = x.abs() * 15. + 1. - self.fraction;
        let i = delay as usize;
        let level = self.history[i] + (self.history[i + 1] - self.history[i]) * delay.fract();
        let phase = self.phase - x.abs() * 2.4;
        let gain = 3.9 * level * (1. - x.powi(4)) * self.open;
        let carrier = (x * 7.6 - phase).sin();
        let drift = (x * 4.1 + 0.73 * phase).sin();
        (
            gain * (0.78 * carrier + 0.22 * drift),
            gain * (-0.72 * carrier + 0.28 * drift),
        )
    }
}

pub fn poll(s: &mut Indicator, now: f64, tx: &mut Tx) -> bool {
    if matches!(s.mode, Mode::Off | Mode::Notice(_)) {
        return false;
    }
    let dt = s
        .previous
        .replace(now)
        .map_or(0., |prev| (now - prev).clamp(0., 0.06) as f32);
    s.advance(dt);
    if s.mode != Mode::Off {
        tx.wake_after_key(rune::WakeKey::new(1), Duration::from_millis(16));
    }
    tx.instant();
    true
}

fn mix(a: Color, b: Color, f: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * f,
        g: a.g + (b.g - a.g) * f,
        b: a.b + (b.b - a.b) * f,
        a: 1.,
    }
}

// Recreate one second of synthetic peaks so each option shows the same
// syllables, including when the picker is first opened or motion is reduced.
pub fn preview(style: Style, lang: Language, tick: u32) -> El {
    let mut s = Indicator {
        style,
        lang,
        mode: Mode::Recording,
        open: 1.,
        ..Default::default()
    };
    for i in 0..32 {
        let t = (tick + i) as f32 * 0.034;
        let envelope = (0.5 + 0.5 * (t * 12.).sin()).powi(3);
        s.peak((6. + envelope * (3400. + 2800. * (t * 5.).cos())) as u16);
        s.advance(0.034);
    }
    s.phase += tick as f32 * 0.272;
    display(&s, false)
}

pub fn view(s: &Indicator, cx: &mut Cx<Indicator>) -> El {
    display(s, cx.is_reduced_motion())
}

fn lab_level(sample: u16) -> f32 {
    ((20. * (f32::from(sample) / 32768.).log10() + 80.) / 80.).clamp(0., 1.)
}

fn wave(s: &Indicator, p: f32, reduced: bool, message: &str) -> El {
    let mut plot = row().size(SIZE.0, SIZE.1).label(s.lang.text(message));
    let right = if s.docked {
        SIZE.0
    } else {
        (SIZE.0 + s.style.width()) / 2.
    };
    let red = rgb(0xff3928);
    for (i, &sample) in s.peaks.iter().rev().enumerate() {
        let reveal = (p * 34. - i as f32).clamp(0., 3.) / 3.;
        if reveal == 0. {
            break;
        }
        let height = if reduced {
            4.
        } else if s.mode == Mode::Processing {
            3. + 6. * (s.age * 8. - i as f32 * 0.22).sin().powi(4)
        } else {
            (24. * lab_level(sample)).max(3.)
        };
        let h = height * reveal;
        plot = plot.child(
            col()
                .absolute(right - 3. - i as f32 * 4., (SIZE.1 - h) / 2.)
                .size(3., h)
                .radius(0.75)
                .fill(red),
        );
    }
    plot
}

pub fn display(s: &Indicator, reduced: bool) -> El {
    let orange = rgb(0xff5d19);
    let ivory = rgb(0xfff8e6);
    let dark = rgb(0x171816);
    let root = row().size(SIZE.0, SIZE.1).center();
    let case = |w| {
        let frame = row().size(w, 28.).radius(7.).fill(rgb(0x61625d)).center();
        if s.docked {
            frame.absolute(SIZE.0 - w, 0.)
        } else {
            frame
        }
    };
    let face = |w: f32| row().size(w - 2., 26.).radius(6.).fill(dark);
    let lamp = |color| col().size(9., 9.).radius(4.5).fill(color);
    let message = match s.mode {
        Mode::Off => return root,
        Mode::Notice(key) => {
            return root.child(case(298.).child(
                face(298.).center().gap(9.).child(lamp(orange)).child(label(
                    s.lang.text(key),
                    13.,
                    550.,
                    ivory,
                )),
            ));
        }
        Mode::Recording => "Walkie · Aufnahme",
        Mode::Processing | Mode::Closing => "Walkie · Hex …",
    };
    let p = if reduced { 1. } else { s.open };
    if s.style == Style::Wave {
        return wave(s, p, reduced, message);
    }
    let full = s.style.width();
    let width = 32. + (full - 32.) * (p * p * (3. - 2. * p));
    let mut panel = face(width).label(s.lang.text(message)).child(
        lamp(if s.mode == Mode::Recording {
            orange
        } else {
            ivory
        })
        .absolute(10.5, 8.5),
    );
    if width > 40. {
        panel = panel.child(col().absolute(24., 4.).size(1., 18.).fill(rgb(0x484944)));
    }
    if s.style == Style::Lab {
        let peak = *s.peaks[26..].iter().max().unwrap();
        let db = |v: u16| 20. * (f32::from(v) / 32768.).log10();
        let reading = match s.mode {
            Mode::Processing | Mode::Closing => "HEX".into(),
            _ if !s.usb => "REC".into(),
            _ if peak >= 32767 => "CLIP".into(),
            _ if peak == 0 => "−∞".into(),
            _ => format!("{:.1}", db(peak)),
        };
        let dim = rgb(0xadafa8);
        if width > 82. {
            let unit = if s.usb && s.mode == Mode::Recording {
                "dBFS"
            } else {
                "WALKIE"
            };
            panel = panel.child(
                col()
                    .absolute(32., 0.)
                    .size(41., 26.)
                    .center()
                    .child(label(
                        &reading,
                        12.,
                        600.,
                        if reading == "CLIP" {
                            rgb(0xff4433)
                        } else {
                            ivory
                        },
                    ))
                    .child(label(unit, 8., 550., dim)),
            );
        }
        for (i, &sample) in s.peaks.iter().enumerate() {
            let x = 79. + i as f32 * 3.8;
            if x + 9. > width {
                break;
            }
            let level = lab_level(sample);
            let h = if reduced { 1. } else { (level * 20.).max(1.) };
            let color = if sample >= 32767 {
                rgb(0xff4433)
            } else if level > 0.15 {
                orange
            } else {
                rgb(0x71736d)
            };
            panel = panel.child(col().absolute(x, 13. - h / 2.).size(2.8, h).fill(color));
        }
        return root.child(case(width).child(panel));
    }
    let off = rgb(0x353632);
    let half = (width - 36.) * 0.5;
    for column in -COLUMNS / 2..=COLUMNS / 2 {
        let offset = column as f32 * PITCH;
        if offset.abs() > half {
            continue;
        }
        let x = column as f32 / (COLUMNS / 2) as f32;
        let (a, b) = s.traces(x, reduced);
        let scan = if s.mode == Mode::Processing && !reduced {
            (1. - (x.abs() - (s.age * 4.).cos().abs()).abs() * 6.).max(0.)
        } else {
            0.
        };
        for line in -4..=4 {
            let energy = |height: f32| (1. - (height - line as f32).abs() / 1.32).max(0.).powi(2);
            let white = energy(a);
            let amber = energy(b);
            let strength = (0.38 + 0.62 * (a - b).abs().min(1.)) * (1. - 0.68 * x.powi(6));
            let tint = mix(orange, ivory, white / (white + amber + 0.001));
            let color = mix(off, tint, white.max(amber) * strength);
            let color = if line == 0 {
                mix(color, ivory, scan)
            } else {
                color
            };
            panel = panel.child(
                col()
                    .absolute(28. + half + offset - 1., 12. + line as f32 * 2.5)
                    .size(2., 2.)
                    .radius(1.)
                    .fill(color),
            );
        }
    }
    root.child(case(width).child(panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_wave_fits_the_reserved_menu_space() {
        let s = Indicator::default();
        assert_eq!(Style::Wave.width(), (s.peaks.len() - 1) as f32 * 4. + 3.);
        assert_eq!(lab_level(0), 0.);
        assert_eq!(lab_level(32768), 1.);
        assert!(lab_level(300) < lab_level(3000));
    }

    #[test]
    fn lab_retains_style_but_resets_levels_between_takes() {
        let mut s = Indicator {
            style: Style::Lab,
            ..Default::default()
        };
        s.set(Mode::Recording, Language::German);
        s.peak(32767);
        s.peak(0);
        s.set(Mode::Processing, Language::German);
        assert_eq!(s.peaks[30], 32767);
        s.set(Mode::Recording, Language::German);
        assert!(s.style == Style::Lab && !s.usb);
        assert_eq!(s.peaks, [0; 32]);
    }

    #[test]
    fn speech_splits_the_line_and_reduced_motion_keeps_it_still() {
        let mut s = Indicator::default();
        s.set(Mode::Recording, Language::default());
        for _ in 0..20 {
            s.advance(1. / 60.);
        }
        assert_eq!(s.traces(0., false), (0., 0.));
        s.peak(8000);
        for _ in 0..10 {
            s.advance(1. / 60.);
        }
        let (a, b) = s.traces(0., false);
        assert!((a - b).abs() > 1.);
        assert_eq!(s.traces(0., true), (0., 0.));
    }

    #[test]
    fn quick_restart_preserves_width_but_clears_audio() {
        let mut s = Indicator::default();
        s.set(Mode::Recording, Language::default());
        s.peak(3000);
        s.advance(0.3);
        s.close();
        s.advance(0.1);
        let width = s.open;
        s.set(Mode::Recording, Language::default());
        assert_eq!(s.open, width);
        assert_eq!(s.history, [0.; 18]);
        s.close();
        s.advance(EXIT.as_secs_f32());
        assert!(s.mode == Mode::Off);
    }
}
