use super::{Color, El, col, label, rgb, row};
use std::{
    io::{Read, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    sync::mpsc,
    time::{Duration, Instant},
};

const NAMES: [&str; 4] = ["Orange", "Weiß", "Grau", "Griff"];
const QUERY:&[u8]=b"print('W:',[ui.sw(2),ui.sw(1),ui.sw(0),ui.sw(4),ui.handle(),ui.handle_raw(),fx_pos,sam_pos,ui.shaker()]+ui.acc())\r";

#[derive(Default, Clone, Copy)]
struct Sample {
    down: [bool; 4],
    grip: f32,
    raw: f32,
    fx: u8,
    sample: u8,
    shake: f32,
    axes: [i32; 3],
}

fn parse(line: &str) -> Option<Sample> {
    let v: [f32; 12] = serde_json::from_str(line.strip_prefix("W: ")?).ok()?;
    if !v[..4].iter().all(|&x| x == 0. || x == 1.)
        || ![-1., 0., 1., 2., 3.].contains(&v[6])
        || ![0., 1., 2., 3.].contains(&v[7])
        || !v.iter().all(|x| x.is_finite())
    {
        return None;
    }
    Some(Sample {
        down: [v[0] == 0., v[1] == 0., v[2] == 0., v[3] == 1.],
        grip: v[4],
        raw: v[5],
        fx: (v[6] + 1.) as u8,
        sample: v[7] as u8 + 1,
        shake: v[8],
        axes: [v[9] as i32, v[10] as i32, v[11] as i32],
    })
}

struct Port(std::fs::File, libc::termios);
impl Drop for Port {
    fn drop(&mut self) {
        // The descriptor is still owned by self and the settings came from this port.
        unsafe {
            libc::tcsetattr(self.0.as_raw_fd(), libc::TCSANOW, &self.1);
        }
    }
}
impl Port {
    fn open() -> Result<Self, &'static str> {
        let out = std::process::Command::new("/usr/sbin/ioreg")
            .args(["-r", "-n", "EP-2350 1.1.2", "-l", "-w0"])
            .output()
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
            Ok(Self(f, original))
        }
    }
    fn read_sample(&mut self) -> Result<Sample, &'static str> {
        let err = "Keine Sensordaten · USB prüfen";
        self.0.write_all(QUERY).map_err(|_| err)?;
        let mut buf = [0; 1024];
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
                return std::str::from_utf8(&buf[..used])
                    .ok()
                    .and_then(|s| s.lines().find_map(parse))
                    .ok_or(err);
            }
        }
        Err(err)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Press(usize),
    Release(usize, u128),
}

#[derive(Default)]
struct Monitor {
    sample: Option<Sample>,
    pressed: [Option<Instant>; 4],
    last: Option<Event>,
    peak: f32,
}
impl Monitor {
    fn update(&mut self, s: Sample, now: Instant) {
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

type Reading = Result<(Sample, Instant), &'static str>;
pub(super) struct Panel {
    values: Monitor,
    rx: mpsc::Receiver<Reading>,
    error: Option<&'static str>,
}
impl Panel {
    pub fn open(wake: Option<rune::Waker>) -> Self {
        let (tx, rx) = mpsc::sync_channel(8);
        if !cfg!(test)
            && let Some(wake) = wake
        {
            std::thread::spawn(move || {
                let mut port = Port::open();
                loop {
                    let reading = match &mut port {
                        Ok(p) => p.read_sample().map(|s| (s, Instant::now())),
                        Err(e) => Err(*e),
                    };
                    if tx.send(reading).is_err() {
                        break;
                    }
                    wake();
                    if reading.is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            });
        }
        Self {
            values: Monitor::default(),
            rx,
            error: None,
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(r) = self.rx.try_recv() {
            changed = true;
            match r {
                Ok((s, t)) => self.values.update(s, t),
                Err(e) => {
                    self.values = Monitor::default();
                    self.error = Some(e)
                }
            }
        }
        changed
    }
    pub fn display(&self) -> El {
        let orange = rgb(0xff7235);
        let dim = rgb(0xc3c6bc);
        let mut panel = col()
            .key("monitor")
            .grow(1.)
            .w_full()
            .radius(2.)
            .padding(16.)
            .gap(12.)
            .fill(rgb(0x242522));
        let Some(s) = self.values.sample else {
            return panel
                .center()
                .child(
                    label(self.error.unwrap_or("USB …"), 15., 500., dim)
                        .w_full()
                        .wrap(),
                )
                .child(label("M · zurück", 13., 500., dim));
        };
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
        panel = panel.child(
            row()
                .items_center()
                .w_full()
                .child(leds("FX", s.fx, orange))
                .child(col().grow(1.))
                .child(leds("SAM", s.sample, rgb(0xbde87b)))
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
            panel = panel.child(
                col()
                    .gap(5.)
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .child(label(
                                name,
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
            Some(Event::Press(i)) => format!("{}  ↓", NAMES[i]),
            Some(Event::Release(i, ms)) => format!("{}  ↑   {ms} ms", NAMES[i]),
            None => "—".into(),
        };
        panel
            .child(axes)
            .child(col().grow(1.))
            .child(col().h(1.).w_full().fill(rgb(0x52544e)))
            .child(
                row()
                    .items_center()
                    .w_full()
                    .child(label(&event, 14., 500., orange))
                    .child(col().grow(1.))
                    .child(label("M · zurück", 12., 500., dim)),
            )
    }
    pub fn buttons(&self) -> El {
        let mut r = row().w_full().gap(12.);
        for (i, color) in [0xff6020, 0xfaf9f5, 0x535452].into_iter().enumerate() {
            let down = self.values.sample.is_some_and(|s| s.down[i]);
            r = r.child(
                col()
                    .grow(1.)
                    .items_center()
                    .gap(8.)
                    .child(
                        col().size(62., 46.).radius(5.).fill(rgb(0x393a37)).child(
                            col()
                                .size(62., 42.)
                                .radius(5.)
                                .mt(if down { 4. } else { 0. })
                                .center()
                                .fill(rgb(color))
                                .child(col().size(13., 13.).radius(7.).fill(if down {
                                    rgb(0xbde87b)
                                } else {
                                    rgb(0x30312e)
                                })),
                        ),
                    )
                    .child(label(NAMES[i], 12., 550., rgb(0x191a18))),
            );
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn firmware_polarity_and_slots() {
        let s = parse("W: [0, 1, 0, 1, 0.8, 0.7, -1, 3, 0.41, -80, 90, 16000]").unwrap();
        assert_eq!(s.down, [true, false, true, true]);
        assert_eq!((s.fx, s.sample), (0, 4));
        assert!(parse("W: [0,1]").is_none());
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
