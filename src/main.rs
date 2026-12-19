#[cfg_attr(test, allow(dead_code))] // The UI tests replace live I/O with fixtures.
mod audio;
mod background;
mod monitor;
#[cfg_attr(test, allow(dead_code))]
mod targets;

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
    Recording(Target, Recording),
    Transcribing(Target),
    Draft(Target, String),
    Sending(Target, String),
}

enum ResultEvent {
    Sessions(Result<Vec<Target>, String>),
    Transcript(Result<String, String>),
    Delivery(Result<(), String>),
}

#[derive(Default)]
struct State {
    sessions: Vec<Target>,
    index: usize,
    choosing: bool,
    phase: Phase,
    message: String,
    wake: Option<rune::Waker>,
    pending: Option<Receiver<ResultEvent>>,
    held: Vec<Key>,
    background: background::Background,
    monitor: Option<monitor::Panel>,
}

impl State {
    fn toggle_monitor(&mut self) {
        if self.monitor.take().is_none() && matches!(self.phase, Phase::Idle | Phase::Loading) {
            self.monitor = Some(monitor::Panel::open(self.wake.clone()));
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
        self.phase = match (std::mem::take(&mut self.phase), event) {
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
            Key::Text(s) if matches!(s.as_str(), " " | "o" | "w" | "g" | "m") => s.as_str(),
            Key::Escape => "esc",
            _ => return false,
        };
        if self.held.contains(&event.key) {
            return true;
        }
        self.held.push(event.key.clone());
        if key == "m" || (key == "esc" && self.monitor.is_some()) {
            self.toggle_monitor();
            return true;
        }
        if self.monitor.is_some() {
            return true;
        }
        if self.choosing && key == "esc" {
            self.choosing = false;
            return true;
        }
        match (&self.phase, key) {
            (Phase::Recording(..), "o" | "w" | "g") => {
                self.message = "Aufnahme läuft · Leertaste loslassen".into()
            }
            (Phase::Loading | Phase::Transcribing(_) | Phase::Sending(..), "o" | "w" | "g") => {
                self.message = "Bitte warten · Taste danach erneut drücken".into()
            }
            (Phase::Draft(..), "o" | "w") => {
                self.message = "Ziel gesperrt · Esc verwirft den Entwurf".into()
            }
            (Phase::Idle | Phase::Draft(..), "g") if self.sessions.is_empty() => {
                self.message = "Kein Versand · keine persönliche Session".into()
            }
            (Phase::Idle, "g") => self.message = "Erst ein Diktat aufnehmen".into(),
            (Phase::Idle, "o") => self.reload(),
            (Phase::Idle, "w") if self.sessions.is_empty() => {
                self.message = "Keine Session · O aktualisiert die Liste".into()
            }
            (Phase::Idle, "w") if !self.sessions.is_empty() => {
                self.index = (self.index + 1) % self.sessions.len();
                self.choosing = true;
                self.message.clear();
            }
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
                self.phase = Phase::Idle;
                self.message.clear();
            }
            (Phase::Draft(target, body), "g") if !self.sessions.is_empty() => {
                let (target, body) = (target.clone(), body.clone());
                self.phase = Phase::Sending(target.clone(), body.clone());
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

fn microphone(active: bool, orange: Color) -> El {
    let part =
        |x, y, w, h, radius, color| col().absolute(x, y).size(w, h).radius(radius).fill(color);
    let shell = rgb(0xece8e4);
    let metal = rgb(0x89898b);
    let mut mic = col().size(102., 121.).label("EP–2350 FX–MIC").child(
        part(if active { 14. } else { 8. }, 18., 25., 70., 2., orange).rotate(if active {
            -0.04
        } else {
            -0.28
        }),
    );
    for (y, color) in [(14., orange), (42., shell), (89., metal)] {
        mic = mic.child(part(92., y, 9., 11., 1.6, color).child(part(
            2.,
            1.,
            6.,
            1.,
            0.5,
            Color::WHITE.alpha(0.35),
        )));
    }
    let mut front = part(17., 0., 77., 121., 1.5, shell)
        .child(part(0., 0., 77., 66., 1.5, metal))
        .child(label("MIC", 12., 500., rgb(0x19191b)).absolute(10., 75.))
        .child(label("FX", 6., 550., rgb(0xf34a17)).absolute(32., 76.));
    for y in [68.5, 112.] {
        for x in [2.5, 68.] {
            front = front.child(
                part(x, y, 6.5, 6.5, 3.25, rgb(0xc6c2bf)).child(part(0.3, 0.6, 6., 6., 3., shell)),
            );
        }
    }
    for y in [8., 35.5] {
        front = front.child(part(63., y, 6., 22.5, 3., rgb(0x484849)).child(part(
            0.6,
            0.6,
            4.8,
            21.3,
            2.4,
            rgb(0xb3b3b4),
        )));
    }
    // The EP grille has a recessed perimeter and two narrow banks beside the speaker.
    for j in 0..12 {
        for i in 0..14 {
            let speaker = (1..=10).contains(&i) && (1..=10).contains(&j);
            if !speaker && i != 0 && i != 13 && j != 0 && j != 11 {
                continue;
            }
            front = front.child(part(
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
    for y in [9., 36.5] {
        for j in 0..4 {
            front = front.child(part(64.1, y + j as f32 * 5.5, 3.8, 3.8, 2., rgb(0x606063)));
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
const LOCAL: &rune::Icon = symbol!("walkie-local", "M4 5H20V16H4Z M2 19H22");
const TRASH: &rune::Icon = symbol!(
    "walkie-trash",
    "M4 6H20 M9 6V3H15V6 M6 6L7 21H17L18 6 M10 10V17 M14 10V17"
);

fn keycap(s: &State, key: &'static str, name: &'static str, face: Color, edge: Color) -> El {
    let pressed = s.held.contains(&Key::Text(key.into()));
    let ink = rgb(0x181916);
    let (symbol, enabled) = match key {
        "o" => (REFRESH, matches!(s.phase, Phase::Idle)),
        "w" => (
            SESSIONS,
            matches!(s.phase, Phase::Idle) && !s.sessions.is_empty(),
        ),
        _ => (
            SEND,
            matches!(s.phase, Phase::Draft(..)) && !s.sessions.is_empty(),
        ),
    };
    let color = if key == "g" { Color::WHITE } else { ink };
    let cap = col()
        .size(62., 42.)
        .radius(5.)
        .fill(face)
        .center()
        .child(rune::icon(symbol, 22.).color(if enabled { color } else { color.alpha(0.42) }));
    col()
        .items_center()
        .grow(1.)
        .gap(8.)
        .key(key)
        .role("button")
        .label(name)
        .help(if key != "o" && s.sessions.is_empty() {
            "Keine Session · O aktualisiert die Liste"
        } else {
            name
        })
        .cursor(rune::Cursor::Pointer)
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
        .child(
            col()
                .size(62., 46.)
                .radius(5.)
                .fill(edge)
                .child(cap.mt(if pressed { 3. } else { 0. })),
        )
        .child(label(&key.to_uppercase(), 12., 600., ink))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let ink = rgb(0x181916);
    let muted = rgb(0xc3c6bc);
    let orange = rgb(0xff6020);
    let local = s.sessions.is_empty();
    let recording = matches!(s.phase, Phase::Recording(..));
    let (status, draft) = match &s.phase {
        Phase::Idle => ("", ""),
        Phase::Loading => ("Suche …", ""),
        Phase::Recording(..) => ("REC", ""),
        Phase::Transcribing(..) => ("Hex …", ""),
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
            .hit()
            .help("Esc · Entwurf verwerfen")
            .child(rune::icon(TRASH, 16.).color(muted))
            .child(label("esc", 13., 500., muted));
    } else if matches!(s.phase, Phase::Idle | Phase::Recording(..)) {
        footer = footer
            .hit()
            .help("Leertaste zum Diktieren halten")
            .child(rune::icon(SPACE, 23.).color(if recording { orange } else { muted }));
    }
    let preview = col().key("preview").w_full().grow(1.).min_h(0.);
    let preview = if s.choosing && matches!(s.phase, Phase::Idle) {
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
        preview.center().child(microphone(recording, orange))
    } else {
        preview
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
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
                if !s.background.active {
                    s.release();
                }
            }
        })
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.)
                .child(
                    row()
                        .grow(1.)
                        .items_center()
                        .hit()
                        .window_drag()
                        .cursor(rune::Cursor::Grab)
                        .child(label("walkie", 27., 700., ink))
                        .child(col().grow(1.))
                        .child(label("EP–2350", 12., 550., rgb(0x484944))),
                )
                .child(
                    col()
                        .key("sensors")
                        .size(30., 30.)
                        .center()
                        .radius(5.)
                        .fill(if s.monitor.is_some() {
                            ink
                        } else {
                            rgb(0xdad9d3)
                        })
                        .role("button")
                        .label("Sensoren")
                        .help("Sensoren · M")
                        .cursor(rune::Cursor::Pointer)
                        .on_press(|s: &mut State| s.toggle_monitor())
                        .child(rune::icon(SENSORS, 21.).color(if s.monitor.is_some() {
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
                            s.monitor = None;
                            tx.close_window()
                        })
                        .child(label("×", 22., 400., ink)),
                ),
        )
        .child(if let Some(panel) = &s.monitor {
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
        })
        .child(if let Some(panel) = &s.monitor {
            panel.buttons()
        } else {
            row()
                .w_full()
                .gap(12.)
                .child(keycap(s, "o", "Aktualisieren", orange, rgb(0xb54112)))
                .child(keycap(s, "w", "Session", rgb(0xfaf9f5), rgb(0xa6a59f)))
                .child(keycap(s, "g", "Senden", rgb(0x535452), rgb(0x292a28)))
        })
}

const DEFAULT_SIZE: (f32, f32) = (420., 476.);

fn app() -> AppSpec<State> {
    AppSpec {
        setup: Some(|s: &mut State, wake| {
            s.wake = Some(wake);
            if !cfg!(test) && std::env::var("WALKIE_MONITOR").as_deref() == Ok("1") {
                s.toggle_monitor();
            }
            s.reload();
        }),
        poll: Some(|s, _, tx| {
            background::poll(s);
            let sensor_change = s.monitor.as_mut().is_some_and(monitor::Panel::poll);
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
        TrayEvent::Activate { .. } => handle.open(),
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => handle.open(),
            "reset" => {
                handle.open();
                if let Some(w) = window.lock().unwrap().as_ref() {
                    w.resize_instant(DEFAULT_SIZE);
                }
            }
            "hide" => {
                handle.update(|s, _| s.monitor = None);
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
                s.monitor = None;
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
        s.down(&key("w"));
        assert!(s.choosing);
        s.down(&key("o"));
        let mut reversed = list().unwrap();
        reversed.reverse();
        s.complete(ResultEvent::Sessions(Ok(reversed)));
        assert!(!s.choosing);
        assert_eq!(s.sessions[s.index].title, "Second");
    }
    #[test]
    fn monitor_isolates_controls_and_preserves_drafts() {
        let mut s = State::default();
        s.down(&key("m"));
        assert!(s.monitor.is_some());
        s.down(&key(" "));
        s.down(&key("g"));
        assert!(matches!(s.phase, Phase::Idle));
        s.toggle_monitor();
        s.phase = Phase::Draft(Target::preview(), "draft".into());
        s.toggle_monitor();
        assert!(s.monitor.is_none());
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
        s.down(&key("w"));
        assert!(s.message.contains("Keine Session"));
        s.down(&key("o"));
        assert!(matches!(s.phase, Phase::Loading));
        s.down(&key("g"));
        assert!(s.message.contains("warten"));
        finish(&mut s);
        s.held.clear();
        s.down(&key("g"));
        assert!(s.message.contains("Diktat"));
    }
    #[test]
    fn preview_without_sessions_never_sends() {
        let mut s = State::default();
        s.down(&key(" "));
        s.release();
        finish(&mut s);
        s.down(&key("g"));
        assert!(matches!(s.phase, Phase::Draft(..)));
        assert!(s.message.contains("Kein Versand"));
        s.down(&key("o"));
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
    fn hold_freezes_session_and_send_requires_a_fresh_press() {
        let mut s = State {
            sessions: list().unwrap(),
            ..Default::default()
        };
        s.down(&key("w"));
        s.held.clear();
        s.down(&key(" "));
        s.down(&key("w"));
        s.down(&key("o"));
        assert_eq!(s.index, 1);
        s.release();
        s.down(&key("g"));
        finish(&mut s);
        s.down(&key("g"));
        assert!(matches!(&s.phase, Phase::Draft(t,b) if t.title == "Second" && b == "Draft"));
        assert!(s.pending.is_none());
        s.held.clear();
        s.down(&key("g"));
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
        rt.key(key("w"));
        rt.key_up(key("w"));
        rt.frame(0.016);
        assert!(rt.state.choosing);
        rt.key(key(" "));
        rt.frame(0.016);
        assert!(!rt.state.choosing);
        rt.key_up(key(" "));
        rt.frame(0.016);
        finish(&mut rt.state);
        rt.key(key("w"));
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
        s.down(&key("g"));
        assert!(matches!(s.phase, Phase::Idle));
        assert!(s.pending.is_none());
    }
}
