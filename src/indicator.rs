use crate::{Language, label, rgb};
use rune::{Color, Cx, El, Tx, col, row};
use std::time::Duration;

pub const EXIT: Duration = Duration::from_millis(220);
pub const SIZE: (f32, f32) = (300., 40.);
const COLUMNS: i32 = 43;
const PITCH: f32 = 3.;
const WIDTH: f32 = 162.;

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

pub fn view(s: &Indicator, cx: &mut Cx<Indicator>) -> El {
    display(s, cx.is_reduced_motion())
}

pub fn display(s: &Indicator, reduced: bool) -> El {
    let orange = rgb(0xff5d19);
    let ivory = rgb(0xfff8e6);
    let dark = rgb(0x171816);
    let root = row().size(SIZE.0, SIZE.1).center();
    let case = |w| row().size(w, 36.).radius(8.).fill(rgb(0x61625d)).center();
    let face = |w: f32| row().size(w - 2., 34.).radius(7.).fill(dark);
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
    let width = 32. + (WIDTH - 32.) * (p * p * (3. - 2. * p));
    let mut panel = face(width).label(s.lang.text(message)).child(
        lamp(if s.mode == Mode::Recording {
            orange
        } else {
            ivory
        })
        .absolute(10.5, 12.5),
    );
    if width > 40. {
        panel = panel.child(col().absolute(24., 6.).size(1., 22.).fill(rgb(0x484944)));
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
                    .absolute(28. + half + offset - 1., 16. + line as f32 * PITCH)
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
