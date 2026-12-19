#[cfg_attr(test, allow(dead_code))] // The UI tests replace live I/O with fixtures.
mod audio;
mod background;
mod monitor;
#[cfg_attr(test, allow(dead_code))]
mod targets;
mod usb_meter;

use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, ScrollSpec, TextStyle, col, row, text};
use std::sync::mpsc::{self, Receiver};
#[cfg(test)]
use tests::{Recording, Target, list, send};
#[cfg(not(test))]
use {
    audio::Recording,
    targets::{Target, list, send},
};

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Loading,
    Usb(Target, UsbSession),
    Recording(Target, Recording),
    Transcribing(Target),
    Draft(Target, String),
    Sending(Target, String),
}
struct UsbSession {
    events: Receiver<monitor::Capture>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ready: bool,
    active: bool,
}
impl Drop for UsbSession {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

enum ResultEvent {
    Raw(Result<std::path::PathBuf, String>, Option<&'static str>),
    DebugFailed(Result<String, String>),
    UsbTranscript(Result<String, String>),
    Sessions(Result<Vec<Target>, String>),
    Transcript(Result<String, String>),
    Delivery(Result<(), String>),
}

#[derive(Default)]
struct State {
    debug: bool,
    raw: bool,
    attachment: Option<std::path::PathBuf>,
    standby: Option<UsbSession>,
    usb_blocked: bool,
    previous_draft: Option<String>,
    sessions: Vec<Target>,
    index: usize,
    choosing: bool,
    phase: Phase,
    message: String,
    wake: Option<rune::Waker>,
    pending: Option<Receiver<ResultEvent>>,
    held: Vec<Key>,
    mouse_key: Option<&'static str>,
    covers_off: [bool; 2],
    background: background::Background,
    monitor: bool,
    sensors: Option<monitor::Panel>,
}

impl State {
    fn toggle_mode(&mut self, raw: bool) {
        if self.monitor
            || !(matches!(self.phase, Phase::Idle)
                || (!raw && matches!(self.phase, Phase::Draft(..))))
        {
            return;
        }
        self.standby = None;
        if raw {
            self.raw = !self.raw;
        } else {
            self.debug = !self.debug;
        }
        self.message = if self.debug {
            "Debug · WAV + JSON lokal".into()
        } else {
            String::new()
        };
    }
    fn stop_usb(&mut self) {
        if let Phase::Usb(target, _) = &self.phase {
            self.phase = self
                .previous_draft
                .take()
                .map_or(Phase::Idle, |body| Phase::Draft(target.clone(), body));
        }
    }
    fn sync_grip(&mut self) -> bool {
        if !matches!(self.phase, Phase::Idle | Phase::Draft(..))
            || self.monitor
            || self.attachment.is_some()
        {
            return self.standby.take().is_some();
        }
        if self.standby.is_some() {
            return self.poll_standby();
        }
        let Some(panel) = self.sensors.as_ref().filter(|p| p.twin().is_some()) else {
            self.usb_blocked = false;
            return false;
        };
        if self.usb_blocked {
            return false;
        }
        let cancel = std::sync::Arc::default();
        match panel.request(std::sync::Arc::clone(&cancel), self.debug) {
            Ok(events) => {
                self.standby = Some(UsbSession {
                    events,
                    cancel,
                    ready: false,
                    active: false,
                });
            }
            Err(e) => {
                self.usb_blocked = true;
                self.message = e.into();
            }
        }
        true
    }
    fn poll_standby(&mut self) -> bool {
        let Some(session) = self.standby.as_mut() else {
            return false;
        };
        match session.events.try_recv() {
            Ok(monitor::Capture::Ready) => session.ready = true,
            Ok(monitor::Capture::Started) => {
                session.active = true;
                let target = if let Phase::Draft(target, body) = std::mem::take(&mut self.phase) {
                    self.previous_draft = Some(body);
                    target
                } else {
                    self.sessions
                        .get(self.index)
                        .cloned()
                        .unwrap_or_else(Target::preview)
                };
                self.choosing = false;
                self.message.clear();
                self.phase = Phase::Usb(target, self.standby.take().unwrap());
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            other => {
                self.standby = None;
                self.usb_blocked = true;
                self.message = match other {
                    Ok(monitor::Capture::Finished(Err(e))) => e.into(),
                    _ => "USB getrennt".into(),
                };
            }
        }
        true
    }
    fn poll_usb(&mut self) -> bool {
        let Phase::Usb(target, session) = &mut self.phase else {
            return false;
        };
        let mut changed = false;
        loop {
            match session.events.try_recv() {
                Ok(monitor::Capture::Ready) => session.ready = true,
                Ok(monitor::Capture::Started) => session.active = true,
                Ok(monitor::Capture::Finished(Ok(take))) => {
                    self.phase = Phase::Transcribing(target.clone());
                    #[cfg(not(test))]
                    {
                        let raw = self.raw;
                        self.work(move || audio::process(take, raw));
                    }
                    #[cfg(test)]
                    self.work(move || {
                        assert!(!take.pcm.is_empty());
                        ResultEvent::UsbTranscript(Ok("USB Test".into()))
                    });
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                other => {
                    self.message = match other {
                        Ok(monitor::Capture::Finished(Err(e))) => e.into(),
                        _ => "USB getrennt".into(),
                    };
                    self.stop_usb();
                    return true;
                }
            }
            changed = true;
        }
    }
    fn pressed(&self, name: &str) -> bool {
        self.mouse_key == Some(name)
            || self
                .held
                .iter()
                .any(|k| matches!(k, Key::Text(t) if t == name))
    }

    fn twin(&self, mut live: monitor::Twin) -> monitor::Twin {
        for (button, key) in live.buttons.iter_mut().zip(["a", "s", "d"]) {
            *button |= self.pressed(key);
        }
        if self.pressed(" ") || matches!(self.phase, Phase::Recording(..)) {
            live.grip = 1.;
        }
        live
    }
    fn connect(&mut self) {
        if self.sensors.is_none() {
            self.sensors = Some(monitor::Panel::open(self.wake.clone()));
        }
    }
    fn disconnect(&mut self) {
        self.debug = false;
        self.standby = None;
        self.usb_blocked = false;
        self.stop_usb();
        self.monitor = false;
        self.sensors = None;
    }
    fn toggle_monitor(&mut self) {
        self.toggle_panel(false);
    }
    fn lab(&self) -> bool {
        self.monitor && self.sensors.as_ref().is_some_and(monitor::Panel::in_lab)
    }
    fn toggle_panel(&mut self, lab: bool) {
        if self.monitor || matches!(self.phase, Phase::Idle | Phase::Loading) {
            self.connect();
            self.monitor = !self.monitor || self.lab() != lab;
            if let Some(p) = &mut self.sensors {
                p.set_lab(self.monitor && lab);
            }
            if self.monitor
                && let Some(panel) = &mut self.sensors
            {
                panel.reset_peak();
            }
        }
    }
    fn work(&mut self, job: impl FnOnce() -> ResultEvent + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let wake = self.wake.clone();
        self.message.clear();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    fn reload(&mut self) {
        // OpenCode is currently the only agent in the rotation.
        if matches!(self.phase, Phase::Idle) {
            self.phase = Phase::Loading;
            self.choosing = false;
            self.work(|| ResultEvent::Sessions(list()));
        }
    }

    fn complete(&mut self, event: ResultEvent) {
        if let ResultEvent::DebugFailed(result) = event {
            self.complete(ResultEvent::UsbTranscript(result));
            self.message = "Debug-Datei unvollständig · Speicher prüfen".into();
            return;
        }
        if let (Phase::Transcribing(target), ResultEvent::UsbTranscript(result)) =
            (&self.phase, &event)
        {
            let mut body = self.previous_draft.take().unwrap_or_default();
            match result {
                Ok(text) if !text.trim().is_empty() => {
                    if !body.is_empty() {
                        body.push(' ');
                    }
                    body.push_str(text.trim());
                    self.message.clear();
                }
                _ => {
                    self.message = result
                        .as_ref()
                        .err()
                        .cloned()
                        .unwrap_or_else(|| "Keine Sprache erkannt".into());
                }
            };
            self.phase = if body.is_empty() {
                Phase::Idle
            } else {
                Phase::Draft(target.clone(), body)
            };
            self.sync_grip();
            return;
        }
        self.phase = match (std::mem::take(&mut self.phase), event) {
            (Phase::Transcribing(target), ResultEvent::Raw(Ok(path), warning)) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.attachment = Some(path);
                self.message = if warning.is_some() {
                    "WAV lokal · Signal oder Dauer prüfen"
                } else if self.sessions.is_empty() {
                    "WAV lokal · Esc für nächste Aufnahme"
                } else {
                    "WAV lokal · D sendet die Datei"
                }
                .into();
                Phase::Draft(target, name)
            }
            (Phase::Transcribing(_), ResultEvent::Raw(Err(e), _)) => {
                self.message = e;
                Phase::Idle
            }
            (Phase::Loading, ResultEvent::Sessions(result)) => {
                self.message.clear();
                let previous = self.sessions.get(self.index);
                let sessions = result.unwrap_or_else(|e| {
                    self.message = e;
                    vec![]
                });
                self.index = previous
                    .and_then(|old| sessions.iter().position(|t| t.same_session(old)))
                    .unwrap_or(0);
                self.sessions = sessions;
                Phase::Idle
            }
            (Phase::Transcribing(target), ResultEvent::Transcript(Ok(body)))
                if !body.trim().is_empty() =>
            {
                self.message.clear();
                Phase::Draft(target, body)
            }
            (Phase::Transcribing(_), ResultEvent::Transcript(result)) => {
                self.message = result.err().unwrap_or_else(|| "No speech detected".into());
                Phase::Idle
            }
            (Phase::Sending(target, body), ResultEvent::Delivery(Err(e))) => {
                self.message = e;
                Phase::Draft(target, body)
            }
            (Phase::Sending(..), ResultEvent::Delivery(Ok(()))) => {
                self.attachment = None;
                self.message = "Gesendet".into();
                Phase::Idle
            }
            (phase, _) => phase,
        };
    }

    fn release(&mut self) {
        if matches!(self.phase, Phase::Recording(..))
            && let Phase::Recording(target, recording) = std::mem::take(&mut self.phase)
        {
            self.phase = Phase::Transcribing(target);
            self.work(move || ResultEvent::Transcript(recording.finish()));
        }
    }

    fn down(&mut self, event: &KeyEvent) -> bool {
        if event.mods != Default::default() {
            return false;
        }
        let key = match &event.key {
            Key::Text(s) if matches!(s.as_str(), " " | "a" | "s" | "d" | "m" | "l" | "b" | "r") => {
                s.as_str()
            }
            Key::Escape => "esc",
            _ => return false,
        };
        if self.held.contains(&event.key) {
            return true;
        }
        self.held.push(event.key.clone());
        if matches!(key, "b" | "r") {
            self.toggle_mode(key == "r");
            return true;
        }
        if matches!(key, "m" | "l" | " " | "a") && matches!(self.phase, Phase::Idle)
            || matches!(key, "d" | "esc") && matches!(self.phase, Phase::Draft(..))
        {
            self.standby = None;
        }
        if key == "esc" && matches!(self.phase, Phase::Usb(..)) {
            self.stop_usb();
            return true;
        }
        if matches!(key, "m" | "l") || (key == "esc" && self.monitor) {
            self.toggle_panel(key == "l" || key == "esc" && self.lab());
            return true;
        }
        if self.monitor {
            return true;
        }
        if self.choosing && key == "esc" {
            self.choosing = false;
            return true;
        }
        match (&self.phase, key) {
            (Phase::Recording(..), "a" | "s" | "d") => {
                self.message = "Aufnahme läuft · Leertaste loslassen".into()
            }
            (Phase::Loading | Phase::Transcribing(_) | Phase::Sending(..), "a" | "s" | "d") => {
                self.message = "Bitte warten · Taste danach erneut drücken".into()
            }
            (Phase::Draft(..), "a" | "s") => {
                self.message = "Ziel gesperrt · Esc verwirft den Entwurf".into()
            }
            (Phase::Idle | Phase::Draft(..), "d") if self.sessions.is_empty() => {
                self.message = "Kein Versand · keine persönliche Session".into()
            }
            (Phase::Idle, "d") => self.message = "Erst ein Diktat aufnehmen".into(),
            (Phase::Idle, "a") => self.reload(),
            (Phase::Idle, "s") if self.sessions.is_empty() => {
                self.message = "Keine Session · A aktualisiert die Liste".into()
            }
            (Phase::Idle, "s") if !self.sessions.is_empty() => {
                self.index = (self.index + 1) % self.sessions.len();
                self.choosing = true;
                self.message.clear();
            }
            (Phase::Idle, " ") if self.raw => self.message = "RAW · USB-Griff verwenden".into(),
            (Phase::Idle, " ") => {
                self.choosing = false;
                let target = self
                    .sessions
                    .get(self.index)
                    .cloned()
                    .unwrap_or_else(Target::preview);
                self.message.clear();
                match Recording::start() {
                    Ok(r) => self.phase = Phase::Recording(target, r),
                    Err(e) => self.message = e,
                }
            }
            (Phase::Draft(..), "esc") => {
                self.attachment = None;
                self.phase = Phase::Idle;
                self.message.clear();
            }
            (Phase::Draft(target, body), "d") if !self.sessions.is_empty() => {
                let (target, body) = (target.clone(), body.clone());
                self.phase = Phase::Sending(target.clone(), body.clone());
                #[cfg(not(test))]
                if let Some(path) = self.attachment.clone() {
                    self.work(move || ResultEvent::Delivery(targets::send_wave(&target, &path)));
                    return true;
                }
                self.work(move || ResultEvent::Delivery(send(&target, &body)));
            }
            _ => {}
        }
        true
    }
}

fn rgb(hex: u32) -> Color {
    let channel = |n: u32| ((n & 255) as f32 / 255.).powf(2.2);
    Color {
        r: channel(hex >> 16),
        g: channel(hex >> 8),
        b: channel(hex),
        a: 1.,
    }
}

fn label(value: &str, size: f32, weight: f32, color: Color) -> El {
    text(value.to_owned())
        .font(TextStyle::new(size, weight))
        .color(color)
}

const MIC_RADIUS: f32 = 1.5;

fn microphone(twin: monitor::Twin, orange: Color, [top, bottom]: [bool; 2]) -> El {
    let part =
        |x, y, w, h, radius, color| col().absolute(x, y).size(w, h).radius(radius).fill(color);
    let shell = rgb(0xece8e4);
    let metal = rgb(0x89898b);
    let mut mic = col().size(102., 121.).label("EP–2350 FX–MIC").child(
        part(8. + 6. * twin.grip, 18., 25., 70., 2., orange).rotate(-0.28 + 0.24 * twin.grip),
    );
    for ((y, color), pressed) in [(14., orange), (42., shell), (89., metal)]
        .into_iter()
        .zip(twin.buttons)
    {
        mic = mic.child(
            part(if pressed { 87. } else { 92. }, y, 9., 11., 1.6, color).child(part(
                2.,
                1.,
                6.,
                1.,
                0.5,
                Color::WHITE.alpha(0.35),
            )),
        );
    }
    let mut front = part(17., 0., 77., 121., MIC_RADIUS, rgb(0xd0cbc1));
    let dark = rgb(0x333333);
    // Keep the chassis mounted throughout both covers' travel.
    {
        for y in [2., 58., 68., 112.] {
            for x in [2., 69.] {
                front = front.child(part(x, y, 6., 6., 3., shell).child(part(
                    1.,
                    1.,
                    4.,
                    4.,
                    2.,
                    rgb(0x999489),
                )));
            }
        }
        // Both covers cross the same battery compartment.
        front = front
            .child(part(28., 3., 21., 21., 10.5, dark).child(part(
                3.,
                3.,
                15.,
                15.,
                7.5,
                rgb(0x222223),
            )))
            .child(part(21., 52., 35., 21., 4., dark))
            .child(part(23., 33., 31., 62., 1., dark));
        for x in [24., 39.] {
            front = front.child(
                part(x, 34., 14., 60., 2., rgb(0xbab5a8))
                    .child(part(1., 0., 12., 59., 2., rgb(0xf0ebda)))
                    .child(part(2., 0., 3., 59., 1., Color::WHITE.alpha(0.45)))
                    .child(part(1., 4., 12., 2., 0., rgb(0xd69c32)))
                    .child(label("+", 8., 700., rgb(0x548637)).absolute(4., 8.))
                    .child(label("AAA", 5., 700., rgb(0x548637)).absolute(1., 39.))
                    .child(part(5., 54., 4., 1., 0., rgb(0x548637))),
            );
        }
        for x in [21., 53.] {
            front = front.child(part(x, 55., 3., 15., 1., shell));
        }
        {
            // Illustrative 270° sweep; the hardware reports ADC counts, not degrees.
            let angle = ((f32::from(twin.trim.unwrap_or(50)) - 50.) * 2.7).to_radians();
            let slot = rgb(0x9c3512);
            let mut knob = part(10., 98., 15., 15., 7.5, orange)
                .child(part(6.2, 3.5, 2.6, 8., 0.6, slot).rotate(angle))
                .child(part(3.5, 6.2, 8., 2.6, 0.6, slot).rotate(angle));
            knob = knob.child(part(
                6.6 + 5.8 * angle.sin(),
                6.6 - 5.8 * angle.cos(),
                1.8,
                1.8,
                0.9,
                Color::WHITE.alpha(if twin.trim.is_some() { 1. } else { 0. }),
            ));
            let value = twin.trim.map(|v| format!("{v}%")).unwrap_or_default();
            front = front.child(label(&value, 10., 650., dark).absolute(28., 99.5));
            front = front.child(knob);
        }
        front = front.child(part(61., 90., 5., 5., 2.5, dark)).child(
            part(57., 101., 13., 6., 3., rgb(0x96948f))
                .child(part(1., 1., 11., 4., 2., dark))
                .child(part(3., 2.5, 7., 1., 0.5, shell)),
        );
    }
    let cover = |el: El, i: usize, name: &'static str| {
        el.key(["grille", "lid"][i])
            .role("button")
            .label(name)
            .help(name)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut State| s.covers_off[i] = !s.covers_off[i])
    };
    let mut lid = part(
        if bottom { 108. } else { 0. },
        66.,
        77.,
        55.,
        MIC_RADIUS,
        shell,
    )
    .child(label("MIC", 12., 500., rgb(0x19191b)).absolute(10., 9.))
    .child(label("FX", 6., 550., rgb(0xf34a17)).absolute(32., 10.));
    for y in [2.5, 46.] {
        for x in [2.5, 68.] {
            lid = lid.child(
                part(x, y, 6.5, 6.5, 3.25, rgb(0xc6c2bf)).child(part(0.3, 0.6, 6., 6., 3., shell)),
            );
        }
    }
    let mut grille = part(
        if top { -108. } else { 0. },
        0.,
        77.,
        66.,
        MIC_RADIUS,
        metal,
    );
    for y in [8., 35.5] {
        grille = grille.child(part(63., y, 6., 22.5, 3., rgb(0x20211f)));
    }
    // The EP grille has a recessed perimeter and two narrow banks beside the speaker.
    for j in 0..12 {
        for i in 0..14 {
            let speaker = (1..=10).contains(&i) && (1..=10).contains(&j);
            if !speaker && i != 0 && i != 13 && j != 0 && j != 11 {
                continue;
            }
            grille = grille.child(part(
                0.8 + i as f32 * 5.5,
                0.8 + j as f32 * 5.5,
                3.9,
                3.9,
                2.,
                if speaker {
                    rgb(0x222224)
                } else {
                    rgb(0x59595b)
                },
            ));
        }
    }
    front = front
        .child(cover(
            grille,
            0,
            if top {
                "Gitter aufsetzen"
            } else {
                "Gitter abnehmen"
            },
        ))
        .child(cover(
            lid,
            1,
            if bottom {
                "Abdeckung aufsetzen"
            } else {
                "Abdeckung abnehmen"
            },
        ));
    for (y, count, light) in [
        (9., twin.fx, rgb(0xff741a)),
        (36.5, twin.sample, Color::WHITE),
    ] {
        front = front.child(part(63., y - 1., 6., 22.5, 3., rgb(0x484849)).child(part(
            0.6,
            0.6,
            4.8,
            21.3,
            2.4,
            rgb(0xb3b3b4),
        )));
        for j in 0..4 {
            let top = y + j as f32 * 5.5;
            let lit = j < count;
            front = front
                .child(part(
                    62.5,
                    top - 1.6,
                    7.,
                    7.,
                    3.5,
                    light.alpha(if lit { 0.32 } else { 0. }),
                ))
                .child(part(
                    63.9,
                    top - 0.2,
                    4.2,
                    4.2,
                    2.1,
                    if lit { light } else { rgb(0x505054) },
                ));
        }
    }
    mic.child(front)
}

macro_rules! symbol {
    ($name:literal,$path:literal) => {
        &rune::Icon { name:$name, view:24., body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#) }
    };
}
const REFRESH: &rune::Icon = symbol!("walkie-refresh", "M20 5V11H14 M20 11A8 8 0 1 0 19 16");
const SESSIONS: &rune::Icon = symbol!(
    "walkie-sessions",
    "M3 8L12 3L21 8L12 13Z M3 12L12 17L21 12 M3 16L12 21L21 16"
);
const SEND: &rune::Icon = symbol!("walkie-send", "M3 4L21 12L3 20L6 12Z M6 12H20");
const SPACE: &rune::Icon = symbol!("walkie-space", "M2 9V15H22V9");
const SENSORS: &rune::Icon = symbol!("walkie-monitor", "M2 12H6L9 4L14 20L17 12H22");
const LEVELS: &rune::Icon = symbol!(
    "walkie-levels",
    "M4 10V14 M8 6V18 M12 2V22 M16 7V17 M20 10V14"
);
const LOCAL: &rune::Icon = symbol!("walkie-local", "M4 5H20V16H4Z M2 19H22");
const TRASH: &rune::Icon = symbol!(
    "walkie-trash",
    "M4 6H20 M9 6V3H15V6 M6 6L7 21H17L18 6 M10 10V17 M14 10V17"
);

fn key_surface(face: Color, edge: Color, pressed: bool, content: El) -> El {
    let strip = |x, y, w, h, color| col().absolute(x, y).size(w, h).fill(color);
    let shade = rgb(0x151514);
    let travel = if pressed { 3. } else { 0. };
    let mut cap = col()
        .key("cap")
        .absolute(0., travel)
        .size(56., 38.)
        .radius(MIC_RADIUS)
        .fill(face)
        .center()
        .child(content.key("mark"));
    // Keep the plan view rectangular; light rolls off across the last 1.5 pt.
    for (i, light, dark) in [(0., 0.22, 0.27), (0.5, 0.11, 0.14), (1., 0.04, 0.05)] {
        cap = cap
            .child(strip(MIC_RADIUS, i, 53., 0.5, Color::WHITE.alpha(light)))
            .child(strip(MIC_RADIUS, 37.5 - i, 53., 0.5, shade.alpha(dark)))
            .child(strip(i, MIC_RADIUS, 0.5, 35., shade.alpha(dark * 0.4)))
            .child(strip(
                55.5 - i,
                MIC_RADIUS,
                0.5,
                35.,
                shade.alpha(dark * 0.6),
            ));
    }
    // Keep the icon's parent and dimensions stable throughout the press.
    col().size(62., 46.).items_center().child(
        col()
            .size(56., 41.)
            .mt(3.)
            .child(strip(0., 36., 56., 5., edge).radius(MIC_RADIUS))
            .child(cap),
    )
}

fn keycap(s: &State, key: &'static str, name: &'static str, face: Color, edge: Color) -> El {
    let pressed = s.pressed(key);
    let ink = rgb(0x181916);
    let (symbol, enabled) = match key {
        "a" => (REFRESH, matches!(s.phase, Phase::Idle)),
        "s" => (
            SESSIONS,
            matches!(s.phase, Phase::Idle) && !s.sessions.is_empty(),
        ),
        _ => (
            SEND,
            matches!(s.phase, Phase::Draft(..)) && !s.sessions.is_empty(),
        ),
    };
    let color = if key == "d" { Color::WHITE } else { ink };
    let icon = rune::icon(symbol, 20.).color(if enabled { color } else { color.alpha(0.42) });
    col()
        .items_center()
        .grow(1.)
        .gap(8.)
        .key(key)
        .role("button")
        .label(name)
        .help(if key != "a" && s.sessions.is_empty() {
            "Keine Session · A aktualisiert die Liste"
        } else {
            name
        })
        .cursor(rune::Cursor::Pointer)
        .on_pressing_change(move |s: &mut State, down, tx| {
            if down {
                s.mouse_key = Some(key);
            } else if s.mouse_key == Some(key) {
                s.mouse_key = None;
            }
            tx.instant();
        })
        .on_press(move |s: &mut State| {
            let event = KeyEvent {
                key: Key::Text(key.into()),
                mods: Default::default(),
            };
            if !s.held.contains(&event.key) {
                s.down(&event);
                s.held.retain(|k| k != &event.key);
            }
        })
        .child(key_surface(face, edge, pressed, icon))
        .child(label(&key.to_uppercase(), 12., 600., ink))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let ink = rgb(0x181916);
    let muted = rgb(0xc3c6bc);
    let orange = rgb(0xff6020);
    let local = s.sessions.is_empty();
    let recording =
        matches!(s.phase, Phase::Recording(..)) || matches!(&s.phase,Phase::Usb(_,u) if u.active);
    let (status, draft) = match &s.phase {
        Phase::Idle if s.standby.as_ref().is_some_and(|u| u.ready) => ("USB · bereit", ""),
        Phase::Idle if s.standby.is_some() => ("USB …", ""),
        Phase::Idle => ("", ""),
        Phase::Loading => ("Suche …", ""),
        Phase::Usb(_, u) => (
            if u.active {
                "USB · REC"
            } else if u.ready {
                "USB · bereit"
            } else {
                "USB …"
            },
            s.previous_draft.as_deref().unwrap_or(""),
        ),
        Phase::Recording(..) => ("REC", ""),
        Phase::Transcribing(..) if s.raw => ("WAV …", ""),
        Phase::Transcribing(..) => ("Hex …", s.previous_draft.as_deref().unwrap_or("")),
        Phase::Draft(_, body) => ("Entwurf", body.as_str()),
        Phase::Sending(_, body) => ("Sende …", body.as_str()),
    };
    let destination = if local {
        row()
            .hit()
            .label("Nur lokal")
            .help("Nur lokal · keine OpenCode-Session ausgewählt")
            .child(rune::icon(LOCAL, 19.).color(muted))
    } else {
        label(
            &format!("OpenCode   {}/{}", s.index + 1, s.sessions.len()),
            13.,
            500.,
            muted,
        )
    };
    let mut footer = row().w_full().h(24.).center().gap(7.);
    if matches!(s.phase, Phase::Draft(..)) {
        footer = footer
            .child(label(
                if s.standby.as_ref().is_some_and(|u| u.ready) {
                    "Griff · Weiterreden"
                } else if s.standby.is_some() {
                    "USB …"
                } else {
                    ""
                },
                13.,
                550.,
                muted,
            ))
            .hit()
            .help("Esc · Entwurf verwerfen")
            .child(rune::icon(TRASH, 16.).color(muted))
            .child(label("esc", 13., 500., muted));
    } else if matches!(s.phase, Phase::Usb(..) | Phase::Idle | Phase::Recording(..)) {
        let usb = matches!(s.phase, Phase::Usb(..));
        if usb || s.standby.as_ref().is_some_and(|u| u.ready) {
            footer = footer.child(label(
                if recording {
                    "Griff loslassen · Esc bricht ab"
                } else {
                    "Griff halten"
                },
                13.,
                550.,
                if usb { orange } else { muted },
            ));
        }
        if !usb && !s.raw {
            footer = footer
                .hit()
                .help("Leertaste zum Diktieren halten")
                .child(rune::icon(SPACE, 23.).color(if recording { orange } else { muted }));
        }
    }
    let preview = col().key("preview").w_full().grow(1.).min_h(0.);
    let preview = if s.choosing && !s.pressed("s") && matches!(s.phase, Phase::Idle) {
        let mut items = preview
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .gap(4.);
        for (i, t) in s.sessions.iter().enumerate() {
            let selected = i == s.index;
            items = items.child(
                col()
                    .key(format!("session-{i}"))
                    .w_full()
                    .padding(8.)
                    .gap(3.)
                    .radius(2.)
                    .fill(if selected {
                        rgb(0x393a36)
                    } else {
                        rgb(0x242522)
                    })
                    .role("button")
                    .label(t.title.clone())
                    .cursor(rune::Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        if s.choosing && matches!(s.phase, Phase::Idle) && i < s.sessions.len() {
                            s.index = i;
                            s.choosing = false;
                        }
                    })
                    .child(label(
                        &t.project_label(),
                        12.,
                        500.,
                        if selected { orange } else { muted },
                    ))
                    .child(label(&t.title, 15., 500., Color::WHITE).w_full().wrap()),
            );
        }
        items
    } else if draft.is_empty() {
        let twin = s
            .sensors
            .as_ref()
            .and_then(monitor::Panel::twin)
            .unwrap_or_default();
        preview
            .center()
            .child(microphone(s.twin(twin), orange, s.covers_off))
    } else {
        preview
            .scroll(ScrollSpec { stick_bottom: true })
            .child(label(draft, 18., 400., rgb(0xf8f8ed)).w_full().wrap())
    };
    col()
        .key("walkie")
        .w_full()
        .h_full()
        .padding(20.)
        .gap(16.)
        .radius(4.)
        .fill(rgb(0xe8e7e2))
        .key_layer(|s: &mut State, e, _| s.down(e))
        .key_layer_up(|s: &mut State, e, _| {
            let before = s.held.len();
            s.held.retain(|k| k != &e.key);
            if !s.background.active && matches!(&e.key, Key::Text(t) if t == " ") {
                s.release();
            }
            before != s.held.len()
        })
        .on_window_focus(|s: &mut State, focused, _| {
            if !focused {
                s.held.clear();
                s.mouse_key = None;
                if !s.background.active {
                    s.release();
                }
            }
        })
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(
                    row()
                        .grow(1.)
                        .items_center()
                        .hit()
                        .window_drag()
                        .cursor(rune::Cursor::Grab)
                        .child(label("walkie", 27., 700., ink)),
                )
                .child(
                    col()
                        .key("debug-audio")
                        .size(40., 30.)
                        .center()
                        .radius(5.)
                        .fill(if s.debug { orange } else { rgb(0xdad9d3) })
                        .role("button")
                        .label("Debug · WAV und JSON speichern")
                        .help("B · USB-Aufnahmen lokal speichern")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State| s.toggle_mode(false))
                        .child(label("DBG", 11., 650., ink)),
                )
                .child(
                    col()
                        .key("raw-audio")
                        .size(40., 30.)
                        .center()
                        .radius(5.)
                        .fill(if s.raw { orange } else { rgb(0xdad9d3) })
                        .role("button")
                        .label("RAW · WAV ohne Hex")
                        .help("R · WAV ohne Transkription")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State| s.toggle_mode(true))
                        .child(label("RAW", 11., 650., ink)),
                )
                .child(
                    col()
                        .key("lab")
                        .size(30., 30.)
                        .center()
                        .radius(5.)
                        .fill(if s.lab() { ink } else { rgb(0xdad9d3) })
                        .role("button")
                        .label("Audio-Labor")
                        .help("Audio-Labor · L")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State| s.toggle_panel(true))
                        .child(rune::icon(LEVELS, 21.).color(if s.lab() { orange } else { ink })),
                )
                .child(
                    col()
                        .key("sensors")
                        .size(30., 30.)
                        .center()
                        .radius(5.)
                        .fill(if s.monitor && !s.lab() {
                            ink
                        } else {
                            rgb(0xdad9d3)
                        })
                        .role("button")
                        .label("Sensoren")
                        .help("Sensoren · M")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State| s.toggle_monitor())
                        .child(rune::icon(SENSORS, 21.).color(if s.monitor && !s.lab() {
                            orange
                        } else {
                            ink
                        })),
                )
                .child(
                    col()
                        .key("close")
                        .size(28., 28.)
                        .center()
                        .role("button")
                        .label("Walkie ausblenden")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.disconnect();
                            tx.close_window()
                        })
                        .child(label("×", 22., 400., ink)),
                ),
        )
        .child(
            if let Some(panel) = s.sensors.as_ref().filter(|_| s.monitor) {
                panel.display()
            } else {
                col()
                    .key("display")
                    .grow(1.)
                    .min_h(0.)
                    .w_full()
                    .radius(2.)
                    .padding(16.)
                    .gap(9.)
                    .fill(rgb(0x242522))
                    .child(
                        row()
                            .items_center()
                            .w_full()
                            .gap(6.)
                            .child(destination)
                            .child(col().grow(1.))
                            .child(col().size(8., 8.).radius(4.).fill(if recording {
                                orange
                            } else {
                                muted
                            }))
                            .child(label(
                                status,
                                13.,
                                500.,
                                if recording { orange } else { muted },
                            )),
                    )
                    .child(if let Some(t) = s.sessions.get(s.index) {
                        col()
                            .w_full()
                            .help("Session auswählen")
                            .cursor(rune::Cursor::Pointer)
                            .on_press(|s: &mut State| {
                                if matches!(s.phase, Phase::Idle) {
                                    s.choosing = !s.choosing
                                }
                            })
                            .child(
                                label(
                                    &format!("{} · {}", t.project_label(), t.title),
                                    17.,
                                    550.,
                                    Color::WHITE,
                                )
                                .w_full()
                                .wrap(),
                            )
                    } else {
                        col().h(0.)
                    })
                    .child(preview)
                    .child(label(&s.message, 13., 400., muted).w_full().wrap())
                    .child(col().h(1.).w_full().fill(rgb(0x585a54)))
                    .child(footer)
            },
        )
        .child(
            if let Some(panel) = s.sensors.as_ref().filter(|_| s.monitor) {
                panel.buttons()
            } else {
                row()
                    .w_full()
                    .gap(12.)
                    .child(keycap(s, "a", "Aktualisieren", orange, rgb(0xb54112)))
                    .child(keycap(s, "s", "Session", rgb(0xfaf9f5), rgb(0xa6a59f)))
                    .child(keycap(s, "d", "Senden", rgb(0x535452), rgb(0x292a28)))
            },
        )
}

const DEFAULT_SIZE: (f32, f32) = (420., 476.);

fn app() -> AppSpec<State> {
    AppSpec {
        scenes: &[
            ("held-s", |s| s.held.push(Key::Text("s".into()))),
            ("open-mic", |s| s.covers_off = [true, true]),
            ("lab-demo", |s| {
                s.monitor = true;
                s.sensors = Some(monitor::Panel::demo());
            }),
        ],
        setup: Some(|s: &mut State, wake| {
            s.wake = Some(wake);
            if !cfg!(test) && !std::env::args().skip(1).any(|a| a.starts_with("--")) {
                s.connect();
            }
            if !cfg!(test) && std::env::var("WALKIE_MONITOR").as_deref() == Ok("1") {
                s.toggle_monitor();
            }
            s.reload();
        }),
        poll: Some(|s, _, tx| {
            background::poll(s);
            let usb_change = s.poll_usb();
            let sensors = s.sensors.as_mut().is_some_and(|p| p.poll(s.monitor));
            let sensor_change = s.sync_grip() || sensors || usb_change;
            if sensor_change {
                tx.instant();
            }
            if let Some(rx) = &s.pending
                && let Ok(event) = rx.try_recv()
            {
                s.pending = None;
                s.complete(event);
                tx.instant();
                return true;
            }
            sensor_change
        }),
        ..AppSpec::new("Walkie", DEFAULT_SIZE, State::default, view)
    }
}

fn mic_icon() -> rune::TrayIcon {
    // 2x template: preserve the asymmetric grip and three switches at menu-bar size.
    let mut pixels = vec![0u8; 44 * 44 * 4];
    for y in 0..44 {
        for x in 0..44 {
            let body = (13..34).contains(&x) && (5..39).contains(&y);
            let holes = (15..30).contains(&x)
                && (7..22).contains(&y)
                && (x - 15) % 4 < 2
                && (y - 7) % 4 < 2;
            let grip = (10..30).contains(&y) && x >= 5 + (y - 10) / 3 && x < 12;
            let buttons = (34..37).contains(&x) && matches!(y,9..=12|18..=21|30..=33);
            if (body && !holes && y != 24) || grip || buttons {
                pixels[(y * 44 + x) * 4 + 3] = 255;
            }
        }
    }
    rune::TrayIcon::rgba(44, 44, pixels).template(true)
}

fn main() {
    use rune::{Tray, TrayEvent, TrayItem, TraySpec};
    let app = rune::App::new(app()).window_options(
        rune::WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .resizable(true)
            .min_size((360., 464.))
            .max_size((740., 900.))
            .macos(|m| m.corner_radius(4.).shadow(true)),
    );
    if std::env::args().skip(1).any(|a| a.starts_with("--")) {
        app.run();
        return;
    }
    let app = background::install(app);
    let window = std::sync::Arc::new(std::sync::Mutex::new(None));
    let slot = window.clone();
    let app = app.on_window(move |w| {
        *slot.lock().unwrap() = Some(w.clone());
    });
    let handle = app.handle();
    let spec = TraySpec::new("io.github.skeptomenos.walkie", "Walkie", mic_icon())
        .tooltip("Walkie · EP–2350")
        .menu(vec![
            TrayItem::action("open", "Walkie öffnen"),
            TrayItem::action("reset", "Standardgröße · 420 × 476"),
            TrayItem::action("hide", "Ausblenden"),
            TrayItem::Separator,
            TrayItem::action("quit", "Walkie beenden"),
        ]);
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => {
            handle.open();
            handle.update(|s, _| s.connect())
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => {
                handle.open();
                handle.update(|s, _| s.connect())
            }
            "reset" => {
                handle.open();
                handle.update(|s, _| s.connect());
                if let Some(w) = window.lock().unwrap().as_ref() {
                    w.resize_instant(DEFAULT_SIZE);
                }
            }
            "hide" => {
                handle.update(|s, _| s.disconnect());
                handle.hide()
            }
            "quit" => handle.quit(),
            _ => {}
        },
        _ => {}
    });
    match tray {
        Ok(_tray) => app
            .accessory()
            .keep_running()
            .on_close(|s, _| {
                s.disconnect();
                s.held.clear();
                s.release();
                background::poll(s);
            })
            .run(),
        Err(e) => {
            eprintln!("Menüleiste nicht verfügbar: {e}");
            app.run();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    pub struct Target {
        pub title: String,
    }
    impl Target {
        pub fn project_label(&self) -> String {
            "Walkie".into()
        }
        pub fn same_session(&self, other: &Self) -> bool {
            self.title == other.title
        }
        pub fn preview() -> Self {
            Self {
                title: "Local preview only".into(),
            }
        }
    }
    #[test]
    fn refresh_preserves_selected_session_after_reordering() {
        let mut s = State {
            sessions: list().unwrap(),
            ..Default::default()
        };
        s.down(&key("s"));
        assert!(s.choosing);
        s.down(&key("a"));
        let mut reversed = list().unwrap();
        reversed.reverse();
        s.complete(ResultEvent::Sessions(Ok(reversed)));
        assert!(!s.choosing);
        assert_eq!(s.sessions[s.index].title, "Second");
    }
    #[test]
    fn lab_switches_without_starting_dictation() {
        let mut s = State::default();
        s.down(&key("l"));
        assert!(s.lab());
        s.down(&key(" "));
        assert!(matches!(s.phase, Phase::Idle));
        s.down(&key("m"));
        assert!(s.monitor && !s.lab());
        s.toggle_panel(true);
        assert!(s.lab());
        s.toggle_panel(true);
        assert!(!s.monitor && !s.sensors.as_ref().unwrap().in_lab());
    }

    #[test]
    fn monitor_isolates_controls_and_preserves_drafts() {
        let mut s = State::default();
        s.down(&key("m"));
        assert!(s.monitor);
        s.down(&key(" "));
        s.down(&key("d"));
        assert!(matches!(s.phase, Phase::Idle));
        s.toggle_monitor();
        s.phase = Phase::Draft(Target::preview(), "draft".into());
        s.toggle_monitor();
        assert!(!s.monitor);
        assert!(matches!(s.phase, Phase::Draft(..)));
    }

    #[test]
    fn finished_dictation_requests_redraw_without_another_key() {
        let (sender, receiver) = mpsc::channel();
        let mut state = State {
            phase: Phase::Transcribing(Target::preview()),
            pending: Some(receiver),
            ..Default::default()
        };
        let poll = app().poll.unwrap();
        let mut tx = rune::Tx::default();
        assert!(!poll(&mut state, 0., &mut tx));
        sender
            .send(ResultEvent::Transcript(Ok("Hallo".into())))
            .unwrap();
        assert!(poll(&mut state, 0.071, &mut tx));
        assert!(matches!(state.phase, Phase::Draft(_, ref text) if text == "Hallo"));
        assert!(!poll(&mut state, 0.072, &mut tx));
    }

    #[test]
    fn keys_explain_unavailable_actions() {
        let mut s = State::default();
        s.down(&key("s"));
        assert!(s.message.contains("Keine Session"));
        s.down(&key("a"));
        assert!(matches!(s.phase, Phase::Loading));
        s.down(&key("d"));
        assert!(s.message.contains("warten"));
        finish(&mut s);
        s.held.clear();
        s.down(&key("d"));
        assert!(s.message.contains("Diktat"));
    }
    #[test]
    fn preview_without_sessions_never_sends() {
        let mut s = State::default();
        s.down(&key(" "));
        s.release();
        finish(&mut s);
        s.down(&key("d"));
        assert!(matches!(s.phase, Phase::Draft(..)));
        assert!(s.message.contains("Kein Versand"));
        s.down(&key("a"));
        assert!(s.message.contains("gesperrt"));
        assert!(s.pending.is_none());
    }
    pub fn list() -> Result<Vec<Target>, String> {
        Ok(["First", "Second"]
            .map(|title| Target {
                title: title.into(),
            })
            .into())
    }
    pub fn send(_: &Target, _: &str) -> Result<(), String> {
        Err("Simulated failure".into())
    }
    pub struct Recording;
    impl Recording {
        pub fn start() -> Result<Self, String> {
            Ok(Self)
        }
        pub fn finish(self) -> Result<String, String> {
            Ok("Draft".into())
        }
    }
    #[test]
    fn keyboard_mirrors_side_buttons_without_changing_leds() {
        let live = monitor::Twin {
            fx: 2,
            sample: 3,
            ..Default::default()
        };
        let mut s = State::default();
        for (i, k) in ["a", "s", "d"].iter().enumerate() {
            s.held.push(key(k).key.clone());
            let mut expected = live;
            expected.buttons[i] = true;
            assert_eq!(s.twin(live), expected);
            s.held.clear();
            assert_eq!(s.twin(live), live);
        }
    }

    fn key(k: &str) -> KeyEvent {
        KeyEvent {
            key: Key::Text(k.into()),
            mods: Default::default(),
        }
    }
    fn finish(s: &mut State) {
        let event = s
            .pending
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        s.complete(event);
    }
    #[test]
    fn usb_continuation_keeps_text_on_error_pause_and_failed_delivery() {
        let sessions = list().unwrap();
        let mut s = State {
            phase: Phase::Transcribing(sessions[0].clone()),
            previous_draft: Some("Eins.".into()),
            sessions,
            index: 1,
            ..Default::default()
        };
        s.complete(ResultEvent::UsbTranscript(Ok(" Zwei. ".into())));
        assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="First" && b=="Eins. Zwei."));
        for result in [Ok(" ".into()), Err("Hex".into())] {
            s.previous_draft = Some("Eins. Zwei.".into());
            s.phase = Phase::Transcribing(s.sessions[0].clone());
            s.complete(ResultEvent::UsbTranscript(result));
            assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="First" && b=="Eins. Zwei."));
        }
        s.down(&key("d"));
        finish(&mut s);
        assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="First" && b=="Eins. Zwei."));
    }
    #[test]
    fn modes_are_opt_in_and_raw_cannot_mix_with_text() {
        let mut s = State::default();
        assert!(!s.raw && !s.debug);
        s.down(&key("r"));
        s.down(&key("b"));
        assert!(s.raw && s.debug);
        s.phase = Phase::Transcribing(Target::preview());
        s.complete(ResultEvent::Raw(Ok("/fixture/example.wav".into()), None));
        s.toggle_mode(true);
        assert!(s.raw && s.attachment.is_some());
        assert!(!s.sync_grip());
        s.disconnect();
        assert!(!s.debug);
    }
    #[test]
    fn grip_alone_starts_and_appends_at_selected_target() {
        let mut s = State {
            sessions: list().unwrap(),
            ..Default::default()
        };
        for expected in ["USB Test", "USB Test USB Test"] {
            let (tx, events) = mpsc::channel();
            s.standby = Some(UsbSession {
                events,
                cancel: Default::default(),
                ready: false,
                active: false,
            });
            tx.send(monitor::Capture::Ready).unwrap();
            assert!(s.sync_grip());
            if matches!(s.phase, Phase::Idle) {
                s.down(&key("s"));
            }
            tx.send(monitor::Capture::Started).unwrap();
            assert!(s.sync_grip());
            tx.send(monitor::Capture::Finished(Ok(audio::Take {
                pcm: vec![1, 2],
                ..Default::default()
            })))
            .unwrap();
            assert!(s.poll_usb());
            finish(&mut s);
            assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="Second" && b==expected));
        }
    }
    #[test]
    fn usb_grip_freezes_target_and_stops_at_draft() {
        let (tx, events) = mpsc::channel();
        let sessions = list().unwrap();
        let mut s = State {
            phase: Phase::Usb(
                sessions[0].clone(),
                UsbSession {
                    events,
                    cancel: Default::default(),
                    ready: false,
                    active: false,
                },
            ),
            sessions,
            ..Default::default()
        };
        tx.send(monitor::Capture::Ready).unwrap();
        tx.send(monitor::Capture::Started).unwrap();
        assert!(s.poll_usb());
        s.down(&key("s"));
        s.down(&key("d"));
        assert!(matches!(&s.phase,Phase::Usb(_,u) if u.active));
        tx.send(monitor::Capture::Finished(Ok(audio::Take {
            pcm: vec![1, 2],
            ..Default::default()
        })))
        .unwrap();
        assert!(s.poll_usb());
        finish(&mut s);
        assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="First" && b=="USB Test"));
    }
    #[test]
    fn hiding_window_cancels_usb_capture() {
        let (tx, events) = mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut s = State {
            phase: Phase::Usb(
                Target::preview(),
                UsbSession {
                    events,
                    cancel: cancel.clone(),
                    ready: true,
                    active: true,
                },
            ),
            ..Default::default()
        };
        s.disconnect();
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(
            tx.send(monitor::Capture::Finished(Ok(audio::Take::default())))
                .is_err()
        );
        assert!(matches!(s.phase, Phase::Idle));
    }
    #[test]
    fn hold_freezes_session_and_send_requires_a_fresh_press() {
        let mut s = State {
            sessions: list().unwrap(),
            ..Default::default()
        };
        s.down(&key("s"));
        s.held.clear();
        s.down(&key(" "));
        s.down(&key("s"));
        s.down(&key("a"));
        assert_eq!(s.index, 1);
        s.release();
        s.down(&key("d"));
        finish(&mut s);
        s.down(&key("d"));
        assert!(matches!(&s.phase, Phase::Draft(t,b) if t.title == "Second" && b == "Draft"));
        assert!(s.pending.is_none());
        s.held.clear();
        s.down(&key("d"));
        assert!(matches!(s.phase, Phase::Sending(..)));
        finish(&mut s);
        assert!(matches!(&s.phase, Phase::Draft(t,b) if t.title == "Second" && b == "Draft"));
        s.down(&KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        assert!(matches!(s.phase, Phase::Idle));
    }

    #[test]
    fn remove_and_replace_both_covers() {
        let mut rt = rune::Runtime::new(
            State::default(),
            view,
            (420., 476.),
            rune::Env {
                system_dark: true,
                scale: 1.,
            },
        );
        rt.frame(0.);
        for (x, y, expected) in [
            (210., 180., [true, false]),
            (210., 245., [true, true]),
            (102., 180., [false, true]),
            (318., 245., [false, false]),
        ] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            for _ in 0..45 {
                rt.frame(0.016);
            }
            assert_eq!(rt.state.covers_off, expected);
        }
    }

    #[test]
    fn mouse_holds_cap_and_matching_mic_button_until_release() {
        for (i, x) in [80., 210., 340.].into_iter().enumerate() {
            let mut rt = rune::Runtime::new(
                State::default(),
                view,
                (420., 476.),
                rune::Env {
                    system_dark: true,
                    scale: 1.,
                },
            );
            rt.frame(0.);
            rt.pointer_down(x, 410.);
            rt.frame(0.016);
            assert!(rt.state.pressed(["a", "s", "d"][i]));
            assert!(rt.state.twin(Default::default()).buttons[i]);
            rt.pointer_up(x, 410.);
            rt.frame(0.016);
            assert_eq!(rt.state.twin(Default::default()).buttons, [false; 3]);
        }
    }

    #[test]
    fn picker_closes_before_recording_and_cannot_retarget_draft() {
        let mut rt = rune::Runtime::new(
            State {
                sessions: list().unwrap(),
                ..Default::default()
            },
            view,
            DEFAULT_SIZE,
            rune::Env {
                system_dark: true,
                scale: 1.,
            },
        );
        rt.frame(0.);
        rt.key(key("s"));
        rt.key_up(key("s"));
        rt.frame(0.016);
        assert!(rt.state.choosing);
        rt.key(key(" "));
        rt.frame(0.016);
        assert!(!rt.state.choosing);
        rt.key_up(key(" "));
        rt.frame(0.016);
        finish(&mut rt.state);
        rt.key(key("s"));
        rt.frame(0.016);
        assert!(!rt.state.choosing);
        assert!(matches!(&rt.state.phase,Phase::Draft(t,_) if t.title=="Second"));
    }

    #[test]
    fn rune_space_release_starts_transcription() {
        let state = State {
            sessions: list().unwrap(),
            ..Default::default()
        };
        let mut rt = rune::Runtime::new(
            state,
            view,
            (420., 320.),
            rune::Env {
                system_dark: true,
                scale: 1.,
            },
        );
        rt.frame(0.);
        rt.key(key(" "));
        rt.frame(0.016);
        assert!(matches!(rt.state.phase, Phase::Recording(..)));
        rt.key_up(key(" "));
        rt.frame(0.016);
        assert!(matches!(rt.state.phase, Phase::Transcribing(..)));
        finish(&mut rt.state);
        assert!(matches!(rt.state.phase, Phase::Draft(..)));
    }

    #[test]
    fn empty_transcript_cannot_be_sent() {
        let mut s = State {
            phase: Phase::Transcribing(list().unwrap().remove(0)),
            ..Default::default()
        };
        s.complete(ResultEvent::Transcript(Ok("  ".into())));
        s.down(&key("d"));
        assert!(matches!(s.phase, Phase::Idle));
        assert!(s.pending.is_none());
    }
}
