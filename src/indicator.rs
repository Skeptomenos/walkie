use crate::{Language, rgb};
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
    Inserted,
    Posted,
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
    frozen: bool,
    lang: Language,
    previous: Option<f64>,
    age: f32,
    // Keep the scan's clock across delivery, including a sub-frame Hex reply.
    scan_at_delivery: f32,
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
            let open = if matches!(self.mode, Mode::Closing | Mode::Processing) {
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
        self.scan_at_delivery = if self.mode == Mode::Processing {
            self.age
        } else {
            0.
        };
        if self.mode == Mode::Off {
            self.previous = None;
        }
        self.mode = mode;
        self.frozen = false;
        self.age = 0.;
        self.target = 0.;
    }

    pub fn close(&mut self) {
        // Let the overlay fade the last lights without flashing the old plot.
        if self.mode == Mode::Processing {
            self.frozen = true;
            return;
        }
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
    if s.frozen
        || s.mode == Mode::Off
        || (matches!(s.mode, Mode::Inserted | Mode::Posted | Mode::Notice(_)) && s.age >= 0.24)
    {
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

pub fn states(reduced: bool, transition: bool) -> El {
    let mut sheet = col()
        .w_full()
        .h_full()
        .center()
        .gap(10.)
        .fill(rgb(0xd5d6d3));
    let title = |name: &str| crate::label(name, 15., 600., rgb(0x171816));
    let mut headings = row().child(col().w(232.));
    for style in [Style::Matrix, Style::Lab, Style::Wave] {
        headings = headings.child(col().w(SIZE.0).center().child(title(style.name())));
    }
    sheet = sheet.child(headings);
    let rows = if transition {
        [
            ("Aufnahme", Mode::Recording, 0., false),
            ("Hex · 40 ms", Mode::Processing, 0.04, false),
            ("Bestätigt · +40 ms", Mode::Inserted, 0.04, false),
            ("+90 ms", Mode::Inserted, 0.09, false),
            ("+150 ms", Mode::Inserted, 0.15, false),
            ("+220 ms", Mode::Inserted, 0.22, false),
        ]
    } else {
        [
            ("Aufnahme · Stille", Mode::Recording, 0., true),
            ("Aufnahme · Sprache", Mode::Recording, 0., false),
            ("Transkription läuft", Mode::Processing, 0.42, false),
            ("Einfügen bestätigt", Mode::Inserted, 0.25, false),
            ("⌘V ausgelöst · unbestätigt", Mode::Posted, 0.25, false),
            (
                "Fehler · Verlauf prüfen",
                Mode::Notice("Keine Sprache erkannt"),
                0.25,
                false,
            ),
        ]
    };
    for (name, mode, age, silent) in rows {
        let mut line = row().items_center().child(title(name).w(232.));
        for style in [Style::Matrix, Style::Lab, Style::Wave] {
            let mut s = Indicator {
                style,
                open: 1.,
                mode: Mode::Recording,
                ..Default::default()
            };
            for i in 0..32 {
                s.peak(if silent {
                    0
                } else {
                    (8. + (1. + (i as f32 * 0.68).cos()).powi(3) * 720.) as u16
                });
                s.advance(0.034);
            }
            if transition && mode != Mode::Recording {
                s.set(Mode::Processing, Language::German);
                s.advance(0.04);
                if mode == Mode::Inserted {
                    s.set(mode, Language::German);
                    s.advance(age);
                }
            } else {
                s.mode = mode;
                s.age = age;
            }
            line = line.child(display(&s, reduced));
        }
        sheet = sheet.child(line);
    }
    sheet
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
            3. + lab_level(sample) * 10.
        } else {
            (24. * lab_level(sample)).max(3.)
        };
        let (height, color) = s.bar(31 - i, height, red, reduced);
        let h = height * reveal;
        plot = plot.child(
            col()
                .absolute(right - 3. - i as f32 * 4., (SIZE.1 - h) / 2.)
                .size(3., h)
                .radius(0.75)
                .fill(color),
        );
    }
    plot
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Indicator {
    fn scan_time(&self) -> f32 {
        if self.mode == Mode::Processing {
            self.age
        } else {
            self.scan_at_delivery + self.age
        }
    }

    // Blend in place. A fast reply only carries forward the fraction of the
    // scan already visible, so the white processing light never flashes.
    fn weights(&self, x: f32, reduced: bool) -> (f32, f32) {
        let terminal = matches!(self.mode, Mode::Inserted | Mode::Posted | Mode::Notice(_));
        if reduced {
            return (
                f32::from(self.mode == Mode::Processing),
                f32::from(terminal),
            );
        }
        let scan = if self.mode == Mode::Processing {
            self.age
        } else {
            self.scan_at_delivery
        };
        let done = if terminal {
            ease((self.age - 0.045 * (1. - x)) / 0.175)
        } else {
            0.
        };
        (ease(scan / 0.16), done)
    }

    fn lamp_light(&self, reduced: bool) -> Color {
        let (scan, done) = self.weights(0., reduced);
        mix(mix(rgb(0xff5d19), rgb(0xfff8e6), scan), self.lamp(), done)
    }
    fn lamp(&self) -> Color {
        match self.mode {
            Mode::Inserted => rgb(0x49df89),
            Mode::Processing | Mode::Posted | Mode::Closing => rgb(0xfff8e6),
            _ => rgb(0xff5d19),
        }
    }

    // Scan the last syllable toward the lamp. The scan repeats; it isn't
    // an estimate of how much work Hex has left.
    fn scan(&self, x: f32, reduced: bool) -> f32 {
        let head = if reduced {
            0.5
        } else {
            1.12 - (self.scan_time() / 0.82).fract() * 1.24
        };
        ease(1. - (x - head).abs() / 0.14)
    }

    fn bar(&self, i: usize, height: f32, color: Color, reduced: bool) -> (f32, Color) {
        let x = i as f32 / 31.;
        let (scan, done) = self.weights(x, reduced);
        let light = self.scan(x, reduced);
        let height = height + (2. + height * 0.25 + light * 11. - height) * scan;
        let color = mix(color, rgb(0xfff8e6), light * scan);
        let (target, tint) = match self.mode {
            Mode::Inserted | Mode::Posted | Mode::Notice(_) => {
                let shape = match self.mode {
                    Mode::Inserted => [5., 9., 14., 9., 5.],
                    Mode::Posted => [5., 5., 0., 5., 5.],
                    _ => [12., 12., 0., 12., 12.],
                };
                let h = shape.get(i).copied().unwrap_or_default();
                if h > 0. {
                    (h, self.lamp())
                } else {
                    (2., rgb(0x72746e))
                }
            }
            _ => return (height, color),
        };
        (height + (target - height) * done, mix(color, tint, done))
    }

    fn pixel(&self, column: i32, line: i32, reduced: bool, base: Color) -> Color {
        let off = rgb(0x353632);
        let i = column + COLUMNS / 2;
        let x = i as f32 / (COLUMNS - 1) as f32;
        let (scan, done) = self.weights(x, reduced);
        let mut current = base;
        if scan > 0. {
            let light = self.scan(x, reduced);
            let level = lab_level(self.peaks[(x * 31.).round() as usize]);
            let height = level * 2. + light * 2.5;
            let strength = ease(height + 1. - line.abs() as f32) * (0.32 + 0.68 * light);
            current = mix(
                base,
                mix(off, mix(rgb(0xff5d19), rgb(0xfff8e6), light), strength),
                scan,
            );
        }
        let lit = match self.mode {
            Mode::Inserted => {
                let y = if i <= 4 { i - 2 } else { 6 - i };
                (1..=9).contains(&i) && (line == y || line == y + 1)
            }
            Mode::Posted => matches!(i, 2 | 5 | 8) && line == 0,
            Mode::Notice(_) => matches!(i, 4 | 5) && matches!(line, -3..=0 | 2),
            _ => return current,
        };
        let target = if lit {
            self.lamp()
        } else if line == 0 && i >= 12 {
            rgb(0x545650)
        } else {
            off
        };
        let progress = if lit && self.mode == Mode::Inserted && !reduced {
            ease((self.age - i as f32 * 0.011) / 0.105)
        } else {
            done
        };
        mix(current, target, progress)
    }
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
        Mode::Notice(key) => key,
        Mode::Inserted => "Transkript eingefügt",
        Mode::Posted => "⌘V ausgelöst",
        Mode::Processing => "Walkie · Hex …",
        Mode::Recording => "Walkie · Aufnahme",
        Mode::Closing => "Walkie · Hex …",
    };
    let p = if reduced { 1. } else { s.open };
    if s.style == Style::Wave {
        return wave(s, p, reduced, message);
    }
    let full = s.style.width();
    let width = 32. + (full - 32.) * (p * p * (3. - 2. * p));
    let mut panel = face(width)
        .label(s.lang.text(message))
        .child(lamp(s.lamp_light(reduced)).absolute(10.5, 8.5));
    if width > 40. {
        panel = panel.child(col().absolute(24., 4.).size(1., 18.).fill(rgb(0x484944)));
    }
    if s.style == Style::Lab {
        for (i, &sample) in s.peaks.iter().enumerate() {
            let x = 31. + i as f32 * 5.4;
            if x + 9. > width {
                break;
            }
            let level = lab_level(sample);
            let h = (level * if reduced { 10. } else { 20. }).max(1.);
            let color = if sample >= 32767 {
                rgb(0xff4433)
            } else if level > 0.15 {
                orange
            } else {
                rgb(0x71736d)
            };
            let (h, color) = s.bar(i, h, color, reduced);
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
        for line in -4..=4 {
            let energy = |height: f32| (1. - (height - line as f32).abs() / 1.32).max(0.).powi(2);
            let white = energy(a);
            let amber = energy(b);
            let strength = (0.38 + 0.62 * (a - b).abs().min(1.)) * (1. - 0.68 * x.powi(6));
            let tint = mix(orange, ivory, white / (white + amber + 0.001));
            let color = s.pixel(
                column,
                line,
                reduced,
                mix(off, tint, white.max(amber) * strength),
            );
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
    fn no_visual_jump_for_instant_short_or_long_transcriptions() {
        for duration in [0., 0.008, 0.04, 0.16, 0.42, 1.66] {
            let mut s = Indicator {
                mode: Mode::Recording,
                open: 1.,
                ..Default::default()
            };
            let frame = |s: &Indicator| {
                let mut values = Vec::new();
                for i in 0..32 {
                    let (h, c) = s.bar(i, 19., rgb(0xff3928), false);
                    values.extend([h, c.r, c.g, c.b]);
                }
                for column in -21..=21 {
                    for line in -4..=4 {
                        let c = s.pixel(column, line, false, rgb(0xff5d19));
                        values.extend([c.r, c.g, c.b]);
                    }
                }
                let lamp = s.lamp_light(false);
                values.extend([lamp.r, lamp.g, lamp.b]);
                values
            };
            let recording = frame(&s);
            s.set(Mode::Processing, Language::German);
            assert_eq!(frame(&s), recording);
            s.advance(duration);
            let processing = frame(&s);
            s.set(Mode::Inserted, Language::German);
            assert_eq!(frame(&s), processing);
            s.advance(0.23);
            assert_eq!(s.weights(0., false).1, 1.);
        }
    }

    #[test]
    fn scan_moves_toward_the_lamp_and_the_check_draws_at_the_front() {
        let mut s = Indicator {
            mode: Mode::Processing,
            age: 0.41,
            ..Default::default()
        };
        assert!(s.scan(0.5, false) > 0.99);
        s.age = 0.61;
        assert!(s.scan(0.2, false) > s.scan(0.5, false));
        assert!(s.scan(0.5, true) > 0.99);
        s.mode = Mode::Inserted;
        s.age = 0.;
        let green = |color: Color| color.g > color.r * 1.5;
        assert!(!green(s.pixel(-12, -3, false, rgb(0))));
        assert!(green(s.pixel(-12, -3, true, rgb(0))));
        s.age = 0.23;
        assert!(green(s.pixel(-12, -3, false, rgb(0))));
        assert!(green(s.bar(2, 0., rgb(0), false).1));
        assert!(!green(s.bar(31, 0., rgb(0), false).1));
    }

    #[test]
    fn terminal_signals_settle_and_new_takes_reset_their_clock() {
        for mode in [
            Mode::Inserted,
            Mode::Posted,
            Mode::Notice("Keine Sprache erkannt"),
        ] {
            let mut s = Indicator::default();
            s.set(Mode::Recording, Language::German);
            s.set(Mode::Processing, Language::German);
            s.set(mode, Language::German);
            for i in 0..24 {
                poll(&mut s, i as f64 / 60., &mut Tx::default());
            }
            assert!(!poll(&mut s, 1., &mut Tx::default()));
            for reduced in [true, false] {
                let _ = display(&s, reduced);
            }
            s.set(Mode::Recording, Language::German);
            assert_eq!(s.age, 0.);
            assert!(poll(&mut s, 2., &mut Tx::default()));
        }
    }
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
