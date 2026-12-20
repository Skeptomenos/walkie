use super::{Color, El, col, label, rgb, row};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    io::{Read, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    sync::mpsc,
    time::{Duration, Instant},
};

const NAMES: [&str; 4] = ["Orange", "Weiß", "Grau", "Griff"];
const QUERY:&[u8]=b"print('W:',[ui.sw(2),ui.sw(1),ui.sw(0),ui.sw(4),ui.handle(),ui.handle_raw(),fx_pos,sam_pos,ui.shaker()]+ui.acc()+[ui.adc()[3]])\r";

#[derive(Default, Clone, Copy)]
struct Sample {
    battery_mv: Option<u16>,
    trim: u8,
    level: Option<(u16, f32)>,
    down: [bool; 4],
    grip: f32,
    raw: f32,
    fx: u8,
    sample: u8,
    shake: f32,
    axes: [i32; 3],
}

fn trim_percent(adc: u16) -> u8 {
    ((f32::from(adc) - 11.) / 4078. * 100.)
        .round()
        .clamp(0., 100.) as u8
}

fn parse(line: &str) -> Option<Sample> {
    let v: [f32; 13] = serde_json::from_str(line.strip_prefix("W: ")?).ok()?;
    if !v[..4].iter().all(|&x| x == 0. || x == 1.)
        || ![-1., 0., 1., 2., 3.].contains(&v[6])
        || ![0., 1., 2., 3.].contains(&v[7])
        || !v.iter().all(|x| x.is_finite())
        || !(0.0..=4095.).contains(&v[12])
        || v[12].fract() != 0.
    {
        return None;
    }
    Some(Sample {
        battery_mv: None,
        // Measured end stops on firmware 1.1.2. Position, not audio gain.
        trim: trim_percent(v[12] as u16),
        level: None,
        down: [v[0] == 0., v[1] == 0., v[2] == 0., v[3] == 1.],
        grip: v[4],
        raw: v[5],
        fx: (v[6] + 1.) as u8,
        sample: v[7] as u8 + 1,
        shake: v[8],
        axes: [v[9] as i32, v[10] as i32, v[11] as i32],
    })
}

mod led_log;
#[derive(Default)]
struct Lamps {
    signal: std::sync::atomic::AtomicU32,
    journal: std::sync::Mutex<led_log::Journal>,
}
type LampSignal = Arc<Lamps>;
impl Lamps {
    fn set(&self, frame: Option<(u8, u8)>, event: usize, debug: bool) {
        let (mask, level) = frame.unwrap_or_default();
        self.signal.store(
            u32::from_le_bytes([mask, level, event as u8, u8::from(debug)]),
            Ordering::Relaxed,
        );
    }
}
struct Port(
    std::fs::File,
    libc::termios,
    Option<Instant>,
    LampSignal,
    u32,
);
impl Drop for Port {
    fn drop(&mut self) {
        if self.4 & 0xffff != 0 {
            let _ = self
                .0
                .write_all(b"ui.led_control(1);ui.leds(fx_pos,sam_pos)\r");
        }
        // The descriptor is still owned by self and the settings came from this port.
        unsafe {
            libc::tcsetattr(self.0.as_raw_fd(), libc::TCSANOW, &self.1);
        }
    }
}
impl Port {
    fn open(signal: LampSignal) -> Result<Self, &'static str> {
        let out = crate::process::run(
            std::process::Command::new("/usr/sbin/ioreg").args([
                "-r",
                "-n",
                "EP-2350 1.1.2",
                "-l",
                "-w0",
            ]),
            3,
        )
        .map_err(|_| "USB nicht verfügbar")?;
        let info = String::from_utf8_lossy(&out.stdout);
        let ports: Vec<_> = info
            .lines()
            .filter_map(|line| {
                line.split_once("\"IOCalloutDevice\" = \"")?
                    .1
                    .strip_suffix('"')
            })
            .collect();
        let [path] = ports.as_slice() else {
            return Err("Genau ein EP–2350 mit Firmware 1.1.2 verbinden");
        };
        if !info.contains("\"idVendor\" = 9063")
            || !info.contains("\"idProduct\" = 1568")
            || !path
                .strip_prefix("/dev/cu.usbmodemEP")
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err("Unbekanntes USB-Gerät");
        }
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW)
            .open(path)
            .map_err(|_| "USB-Anschluss belegt")?;
        let fd = f.as_raw_fd();
        // The file owns fd throughout. Only read the termios buffer after a successful call.
        unsafe {
            let mut original = std::mem::MaybeUninit::uninit();
            if libc::ioctl(fd, libc::TIOCEXCL as libc::c_ulong) != 0
                || libc::tcgetattr(fd, original.as_mut_ptr()) != 0
            {
                return Err("USB nicht verfügbar");
            }
            let original = original.assume_init();
            let mut raw = original;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(fd, libc::TCSANOW, &raw) != 0 {
                return Err("USB-Konfiguration fehlgeschlagen");
            }
            Ok(Self(f, original, None, signal, u32::MAX))
        }
    }
    fn read_sample(&mut self, lab: bool) -> Result<Sample, &'static str> {
        let err = "Keine Sensordaten · USB prüfen";
        let next = self.3.signal.load(Ordering::Relaxed);
        let probe = next != self.4 && next >> 24 != 0;
        if next != self.4 {
            self.4 = next;
            if next & 0xffff == 0 {
                self.0
                    .write_all(b"ui.led_control(1);ui.leds(fx_pos,sam_pos);")
                    .map_err(|_| err)?;
            } else {
                let mask = next & 255;
                let level = f32::from(next.to_le_bytes()[1]) / 4.;
                write!(self.0,"ui.led_control(0);[ui.led_level(i,{level} if {mask}&(1<<i) else 0) for i in range(8)];").map_err(|_|err)?;
            }
        }
        if probe {
            self.0.write_all(b"print('P:',[list(__import__('struct').unpack('<HH',__import__('uctypes').bytes_at(0x400a800c+i*20,4))) for i in range(5)]);").map_err(|_|err)?;
        }
        let measure = self.2.is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
        if measure {
            self.0
                .write_all(b"print('B:',ui.get_vbat());")
                .map_err(|_| err)?;
            self.2 = Some(Instant::now());
        }
        if lab {
            self.0.write_all(LAB_PREFIX).map_err(|_| err)?;
        }
        self.0.write_all(QUERY).map_err(|_| err)?;
        let mut buf = [0; 2048];
        let mut used = 0;
        let start = Instant::now();
        while used < buf.len() && start.elapsed() < Duration::from_millis(500) {
            match self.0.read(&mut buf[used..]) {
                Ok(0) => break,
                Ok(n) => used += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(3))
                }
                Err(_) => break,
            }
            if buf[..used].ends_with(b">>> ") {
                let text = std::str::from_utf8(&buf[..used]).map_err(|_| err)?;
                let mut sample = text.lines().find_map(parse).ok_or(err)?;
                if probe && let Ok(mut log) = self.3.journal.lock() {
                    log.observe(led_log::observation(next, text));
                }
                if measure {
                    sample.battery_mv = Some(
                        text.lines()
                            .find_map(|line| line.strip_prefix("B: ")?.parse::<f32>().ok())
                            .map_or(0, |v| (v * 1000.).round() as u16),
                    );
                }
                if lab {
                    sample.level = Some(
                        text.lines()
                            .find_map(parse_level)
                            .ok_or("Audioformat nicht erkannt")?,
                    );
                }
                return Ok(sample);
            }
        }
        Err(err)
    }
}

// Inspect the inactive half of the 1.1.2 output ring. Only statistics leave the mic.
const LAB_PREFIX:&[u8]=b"exec(\"import uctypes as u,struct as s\\na,b,c,d=s.unpack('<4I',u.bytes_at(0x50000000,16))\\nif a&~511==0x20008c00 and b==0x50200010 and d&0x1f01==0x901:\\n x=u.bytes_at(0x20008c00+((a&256)^256),256)\\n v=[abs(s.unpack_from('<h',x,i)[0]) for i in range(2,256,8)]\\n print('L:',max(v),sum(k*k for k in v)//32)\",{});";

fn parse_level(line: &str) -> Option<(u16, f32)> {
    let (a, b) = line.strip_prefix("L: ")?.split_once(' ')?;
    let peak = a.parse::<u16>().ok()?;
    let power = b.parse::<u32>().ok()?;
    (peak <= 32768 && power <= u32::from(peak).pow(2)).then_some((peak, (power as f32).sqrt()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Press(usize),
    Release(usize, u128),
}

#[derive(Default)]
struct Monitor {
    connected: Option<Instant>,
    sample: Option<Sample>,
    pressed: [Option<Instant>; 4],
    last: Option<Event>,
    peak: f32,
}
impl Monitor {
    fn update(&mut self, s: Sample, now: Instant) {
        self.connected.get_or_insert(now);
        if let Some(old) = self.sample {
            for i in 0..4 {
                if old.down[i] == s.down[i] {
                    continue;
                }
                if s.down[i] {
                    self.pressed[i] = Some(now);
                    self.last = Some(Event::Press(i));
                } else if let Some(t) = self.pressed[i].take() {
                    self.last = Some(Event::Release(i, (now - t).as_millis()));
                }
            }
        }
        self.peak = self.peak.max(s.shake);
        self.sample = Some(s);
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(super) struct Twin {
    pub trim: Option<u8>,
    pub grip: f32,
    pub buttons: [bool; 3],
    pub fx: u8,
    pub sample: u8,
}
impl From<Sample> for Twin {
    fn from(s: Sample) -> Self {
        let [orange, white, grey, _] = s.down;
        // Quantize sub-pixel jitter so a resting microphone stays still.
        Self {
            trim: Some(s.trim),
            grip: (s.raw.clamp(0., 1.) * 50.).round() / 50.,
            buttons: [orange, white, grey],
            fx: s.fx,
            sample: s.sample,
        }
    }
}
type Reading = Result<(Sample, Instant), &'static str>;
mod capture;
pub(super) use capture::Capture;
pub(super) struct Panel {
    signal: LampSignal,
    pub battery: crate::battery::Gauge,
    requests: mpsc::Sender<capture::Request>,
    lab: Arc<AtomicBool>,
    history: [u16; 80],
    maximum: u16,
    reference: Option<u16>,
    _stop: mpsc::Sender<()>,
    values: Monitor,
    rx: mpsc::Receiver<Reading>,
    error: Option<&'static str>,
}
impl Panel {
    pub fn shutdown(self) {
        // Drain queued samples so the worker can restore the LEDs and close the port.
        drop(self._stop);
        let start = Instant::now();
        while let Some(left) = Duration::from_millis(650).checked_sub(start.elapsed()) {
            if self.rx.recv_timeout(left).is_err() {
                break;
            }
        }
    }
    pub fn finish_led_log(
        &self,
        file: std::fs::File,
        outcome: &str,
        diagnostics: &[serde_json::Value],
    ) -> bool {
        self.signal
            .journal
            .lock()
            .is_ok_and(|mut log| log.finish(file, outcome, diagnostics).is_ok())
    }
    pub fn lights(&self, frame: Option<(u8, u8)>, event: usize, debug: bool) {
        self.signal.set(frame, event, debug);
    }
    #[cfg(test)]
    pub fn lamp_frame(&self) -> [u8; 4] {
        self.signal.signal.load(Ordering::Relaxed).to_le_bytes()
    }
    #[cfg(test)]
    pub fn simulate_buttons(&mut self, buttons: [bool; 3]) {
        let s = self.values.sample.get_or_insert_with(Default::default);
        s.down[..3].copy_from_slice(&buttons);
    }
    pub fn demo() -> Self {
        let mut p = Self::open(None);
        p.set_lab(true);
        for (i, v) in p.history.iter_mut().enumerate() {
            let t = i as f32;
            *v = (8. + 1900. * (t * 0.15).sin().powi(6) * (t * 1.7).cos().abs()) as u16;
        }
        p.maximum = *p.history.iter().max().unwrap();
        p.values.sample = Some(Sample {
            raw: 1.,
            level: Some((p.history[79], p.history[79] as f32 * 0.65)),
            ..Default::default()
        });
        p
    }
    pub fn open(wake: Option<rune::Waker>) -> Self {
        let (tx, rx) = mpsc::sync_channel(8);
        let (stop, cancel) = mpsc::channel();
        let (requests, jobs) = mpsc::channel();
        let lab = Arc::new(AtomicBool::new(false));
        let enabled = lab.clone();
        let signal = LampSignal::default();
        let lamps = signal.clone();
        if !cfg!(test)
            && let Some(wake) = wake
        {
            std::thread::spawn(move || {
                let mut port = Port::open(lamps.clone());
                loop {
                    if matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                        break;
                    }
                    if let Ok(job) = jobs.try_recv() {
                        capture::run(job, port.as_mut().map_err(|e| *e), &wake, &tx);
                    }
                    let reading = match &mut port {
                        Ok(p) => p
                            .read_sample(enabled.load(Ordering::Relaxed))
                            .map(|s| (s, Instant::now())),
                        Err(e) => Err(*e),
                    };
                    if tx.send(reading).is_err() {
                        break;
                    }
                    wake();
                    if reading.is_err() {
                        drop(port);
                        if !matches!(
                            cancel.recv_timeout(Duration::from_secs(2)),
                            Err(mpsc::RecvTimeoutError::Timeout)
                        ) {
                            break;
                        }
                        port = Port::open(lamps.clone());
                    } else {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            });
        }
        Self {
            battery: Default::default(),
            requests,
            signal,
            lab,
            history: [0; 80],
            maximum: 0,
            reference: None,
            _stop: stop,
            values: Monitor::default(),
            rx,
            error: None,
        }
    }
    pub fn twin(&self) -> Option<Twin> {
        self.values.sample.map(Twin::from)
    }
    pub fn reset_peak(&mut self) {
        self.values.peak = 0.;
    }
    pub fn in_lab(&self) -> bool {
        self.lab.load(Ordering::Relaxed)
    }
    pub fn set_lab(&mut self, on: bool) {
        self.reference = None;
        self.lab.store(on, Ordering::Relaxed);
        self.history.fill(0);
        self.maximum = 0;
        if let Some(s) = &mut self.values.sample {
            s.level = None;
        }
    }
    pub fn poll(&mut self, monitor: bool, kind: crate::battery::Kind) -> bool {
        let previous = (self.battery.mv, self.battery.critical);
        let before = self.twin();
        let mut changed = false;
        while let Ok(r) = self.rx.try_recv() {
            changed = true;
            match r {
                Ok((s, t)) => {
                    if let Some(mv) = s.battery_mv {
                        self.battery.update(mv, kind)
                    }
                    if self.in_lab()
                        && let Some((peak, _)) = s.level
                    {
                        self.history.rotate_left(1);
                        self.history[79] = peak;
                        self.maximum = self.maximum.max(peak);
                    }
                    self.error = None;
                    self.values.update(s, t)
                }
                Err(e) => {
                    self.battery = Default::default();
                    self.reference = None;
                    self.history.fill(0);
                    self.maximum = 0;
                    self.values = Monitor::default();
                    self.error = Some(e)
                }
            }
        }
        // The first USB wake can arrive before the native window is presented.
        if monitor
            || self
                .values
                .connected
                .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            changed
        } else {
            before != self.twin() || previous != (self.battery.mv, self.battery.critical)
        }
    }
    pub fn display(&self, lang: crate::Language) -> El {
        let orange = rgb(0xff7235);
        let dim = rgb(0xc3c6bc);
        let panel = col().grow(1.).w_full().padding(16.);
        // Keep the enclosure moving, but never morph the FX row into a
        // centered status message or a live audio measurement.
        let Some(s) = self.values.sample else {
            return panel
                .center()
                .child(
                    label(lang.text(self.error.unwrap_or("USB …")), 15., 500., dim)
                        .key("monitor-connection")
                        .w_full()
                        .wrap(),
                )
                .child(label(lang.text("Esc · zurück"), 13., 500., dim).key("monitor-back"));
        };
        if self.in_lab() {
            let Some((peak, rms)) = s.level else {
                return panel
                    .child(label(lang.text("USB  /  PEGEL"), 12., 600., dim).key("audio-wait"));
            };
            let db = |v: f32| 20. * (v / 32768.).log10();
            let number = |v: f32| {
                if v == 0. {
                    "−∞".to_owned()
                } else {
                    format!("{:.1}", db(v))
                }
            };
            let mut plot = row().w_full().h(84.).items_center().gap(1.);
            for p in self.history {
                let h = ((db(p as f32) + 80.) / 80.).clamp(0., 1.);
                plot = plot.child(col().grow(1.).h((h * 84.).max(1.)).fill(if p >= 32767 {
                    rgb(0xff4433)
                } else if h > 0.15 {
                    orange
                } else {
                    rgb(0x71736d)
                }));
            }
            let readings = col()
                .key("audio-readings")
                .w_full()
                .grow(1.)
                .gap(12.)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .child(label(lang.text("USB  /  PEGEL"), 12., 600., dim))
                        .child(col().grow(1.))
                        .child(label(
                            &format!("{} {:.0} %", lang.text("Griff"), s.raw * 100.),
                            13.,
                            500.,
                            dim,
                        )),
                )
                .child(
                    row()
                        .items_center()
                        .gap(8.)
                        .child(label(&number(peak as f32), 32., 600., Color::WHITE))
                        .child(label("dBFS", 13., 500., dim))
                        .child(col().grow(1.))
                        .child(label(
                            if self.maximum >= 32767 {
                                "CLIP"
                            } else if s.raw < 0.1 {
                                lang.text("Griff drücken")
                            } else {
                                "LIVE"
                            },
                            13.,
                            600.,
                            orange,
                        )),
                )
                .child(plot)
                .child(
                    row()
                        .w_full()
                        .child(label(&format!("RMS  {}", number(rms)), 14., 500., dim))
                        .child(col().grow(1.))
                        .child(label(
                            &format!("Max  {}", number(self.maximum as f32)),
                            14.,
                            600.,
                            Color::WHITE,
                        )),
                )
                .child(col().grow(1.))
                .child(
                    row()
                        .items_center()
                        .w_full()
                        .child(
                            label(
                                &match self.reference {
                                    Some(v) if self.maximum > 0 => format!(
                                        "Δ {:+.1} dB",
                                        db(self.maximum as f32) - db(v as f32)
                                    ),
                                    Some(v) => format!("A {}", number(v as f32)),
                                    None => lang.text("A merken").into(),
                                },
                                13.,
                                550.,
                                orange,
                            )
                            .role("button")
                            .key("compare-level")
                            .help(lang.text("Max als Referenz A speichern und Messung B starten"))
                            .cursor(rune::Cursor::Pointer)
                            .on_press(|s: &mut super::State| {
                                if let Some(p) = &mut s.sensors
                                    && p.maximum > 0
                                {
                                    p.reference = Some(p.maximum);
                                    p.maximum = 0;
                                    p.history.fill(0);
                                }
                            }),
                        )
                        .child(col().grow(1.))
                        .child(
                            label(lang.text("Zurücksetzen"), 13., 550., orange)
                                .role("button")
                                .key("reset-level")
                                .cursor(rune::Cursor::Pointer)
                                .on_press(|s: &mut super::State| {
                                    if let Some(p) = &mut s.sensors {
                                        p.set_lab(true);
                                    }
                                }),
                        ),
                );
            return panel.child(readings);
        }
        let leds = |name: &str, n: u8, color| {
            let mut r = row()
                .items_center()
                .gap(5.)
                .child(label(name, 12., 600., dim));
            for i in 0..4 {
                r = r.child(col().size(9., 9.).radius(4.5).fill(if i < n {
                    color
                } else {
                    rgb(0x51534e)
                }))
            }
            r
        };
        let mut sensors = col()
            .key("sensor-readings")
            .w_full()
            .grow(1.)
            .gap(12.)
            .child(
                row()
                    .items_center()
                    .w_full()
                    .child(leds("FX", s.fx, orange))
                    .child(col().grow(1.))
                    .child(leds("SAM", s.sample, Color::WHITE))
                    .child(col().grow(1.))
                    .child(label("USB", 12., 600., dim)),
            );
        for (name, value, detail) in [
            (
                "Griff",
                s.grip,
                format!("{:.0}%  /  raw {:.0}%", s.grip * 100., s.raw * 100.),
            ),
            (
                "Shake",
                s.shake,
                format!("{:.3}  /  max {:.3}", s.shake, self.values.peak),
            ),
        ] {
            let mut meter = row().w_full().gap(3.);
            for i in 0..24 {
                meter = meter.child(
                    col()
                        .grow(1.)
                        .h(10.)
                        .fill(if (i as f32) < value * 24. - 0.5 {
                            orange
                        } else {
                            rgb(0x494b46)
                        }),
                )
            }
            sensors = sensors.child(
                col()
                    .gap(5.)
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .child(label(
                                lang.text(name),
                                15.,
                                550.,
                                if name == "Griff" && s.down[3] {
                                    orange
                                } else {
                                    Color::WHITE
                                },
                            ))
                            .child(col().grow(1.))
                            .child(label(&detail, 13., 450., dim)),
                    )
                    .child(meter),
            )
        }
        let mut axes = row().w_full();
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(s.axes) {
            axes = axes.child(
                col()
                    .grow(1.)
                    .gap(3.)
                    .child(label(axis, 11., 600., dim))
                    .child(label(&format!("{value:+}"), 16., 500., Color::WHITE)),
            );
        }
        let event = match self.values.last {
            Some(Event::Press(i)) => format!("{}  ↓", lang.text(NAMES[i])),
            Some(Event::Release(i, ms)) => format!("{}  ↑   {ms} ms", lang.text(NAMES[i])),
            None => "—".into(),
        };
        let readings = sensors
            .child(axes)
            .child(col().grow(1.))
            .child(col().h(1.).w_full().fill(rgb(0x52544e)))
            .child(
                row()
                    .items_center()
                    .w_full()
                    .child(label(&event, 14., 500., orange))
                    .child(col().grow(1.))
                    .child(
                        label(lang.text("Maximum löschen"), 12., 500., dim)
                            .role("button")
                            .cursor(rune::Cursor::Pointer)
                            .on_press(|s: &mut super::State| {
                                if let Some(panel) = s.sensors.as_mut() {
                                    panel.reset_peak()
                                }
                            }),
                    ),
            );
        panel.child(readings)
    }
    pub fn buttons(&self, lang: crate::Language) -> El {
        let mut r = row().w_full().gap(12.);
        for (i, color) in [0xff6020, 0xfaf9f5, 0x535452].into_iter().enumerate() {
            let down = self.values.sample.is_some_and(|s| s.down[i]);
            r = r.child(
                col()
                    .grow(1.)
                    .items_center()
                    .gap(8.)
                    .child(super::key_surface(
                        rgb(color),
                        rgb([0xb54112, 0xa6a59f, 0x292a28][i]),
                        down,
                        col().size(11., 11.).radius(5.5).fill(if down {
                            rgb(0xbde87b)
                        } else {
                            rgb(0x30312e)
                        }),
                    ))
                    .child(label(lang.text(NAMES[i]), 12., 550., rgb(0x191a18))),
            );
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_bounds_and_reset() {
        assert_eq!(parse_level("L: 32768 1073741824"), Some((32768, 32768.)));
        assert_eq!(parse_level("L: 0 0"), Some((0, 0.)));
        assert_eq!(parse_level("L: 8 65"), None);
        assert_eq!(parse_level("L: 32769 1"), None);
        let mut p = Panel::demo();
        p.set_lab(false);
        assert!(!p.in_lab());
        assert_eq!(p.maximum, 0);
        assert_eq!(p.history, [0; 80]);
    }
    #[test]
    fn twin_tracks_physical_controls_independently() {
        for i in 0..3 {
            let mut s = parse("W: [1,1,1,1,0.2,0.5,2,1,0,0,0,0,2200]").unwrap();
            s.down[i] = true;
            let twin = Twin::from(s);
            assert_eq!(twin.grip, 0.5);
            assert_eq!((twin.fx, twin.sample), (3, 2));
            assert!(twin.buttons[i]);
            assert_eq!(twin.buttons.iter().filter(|b| **b).count(), 1);
        }
    }
    #[test]
    fn unplug_clears_held_twin_and_reconnect_restores_it() {
        let (tx, rx) = mpsc::sync_channel(2);
        let mut p = Panel {
            signal: Default::default(),
            battery: Default::default(),
            requests: mpsc::channel().0,
            lab: Default::default(),
            history: [0; 80],
            maximum: 0,
            reference: None,
            _stop: mpsc::channel().0,
            values: Monitor::default(),
            rx,
            error: None,
        };
        let r = Ok((
            parse("W: [0,1,1,1,1,1,-1,3,0,0,0,0,11]").unwrap(),
            Instant::now(),
        ));
        for reading in [r, Err("offline"), r] {
            tx.send(reading).unwrap();
            assert!(p.poll(false, Default::default()));
            assert_eq!(p.twin().is_some(), reading.is_ok());
        }
    }
    #[test]
    fn firmware_polarity_and_slots() {
        let s = parse("W: [0, 1, 0, 1, 0.8, 0.7, -1, 3, 0.41, -80, 90, 16000,2200]").unwrap();
        assert_eq!(s.down, [true, false, true, true]);
        assert_eq!((s.fx, s.sample), (0, 4));
        assert!(parse("W: [0,1]").is_none());
    }
    #[test]
    fn trim_tracks_measured_stops_and_disconnect() {
        for (adc, percent) in [
            (10, 0),
            (11, 0),
            (2050, 50),
            (2200, 54),
            (4089, 100),
            (4091, 100),
        ] {
            let s = parse(&format!("W: [1,1,1,0,0,0,-1,0,0,0,0,0,{adc}]")).unwrap();
            assert_eq!(Twin::from(s).trim, Some(percent));
        }
        assert!(parse("W: [1,1,1,0,0,0,-1,0,0,0,0,0,4096]").is_none());
        assert_eq!(Twin::default().trim, None);
    }
    #[test]
    fn edges_are_timed_from_samples() {
        let mut m = Monitor::default();
        let t = Instant::now();
        let mut s = Sample::default();
        m.update(s, t);
        s.down[2] = true;
        m.update(s, t);
        assert_eq!(m.last, Some(Event::Press(2)));
        m.update(s, t + Duration::from_millis(55));
        s.down[2] = false;
        m.update(s, t + Duration::from_millis(123));
        assert_eq!(m.last, Some(Event::Release(2, 123)));
    }
}
