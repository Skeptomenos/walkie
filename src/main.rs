#[cfg_attr(test, allow(dead_code))] // The UI tests replace live I/O with fixtures.
mod audio;
mod background;
mod battery;
mod controls;
mod diagnostics;
#[cfg_attr(test, allow(dead_code))]
mod focus;
mod history;
mod indicator;
mod language;
mod lights;
mod monitor;
mod notch;
mod paste;
mod process;
#[cfg_attr(test, allow(dead_code))]
mod targets;
mod usb_meter;

use audio::lab::Report;
use diagnostics::Outcome;
use language::Language;
use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, ScrollSpec, TextStyle, col, row, text};
use std::sync::mpsc::{self, Receiver};
#[cfg(test)]
use tests::{Recording, Target, list, send, usb_result};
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
    #[cfg(not(test))]
    Archived(Box<history::Entry>, audio::Completed, bool),
    Interrupted,
    Usb(audio::Completed),
    Sessions(Result<Vec<Target>, String>),
    Transcript(Result<String, String>),
    Delivery(Result<(), String>),
}

#[derive(Default)]
struct Lab {
    gain: Option<u8>,
    playback_view: bool,
    enabled: bool,
    clip: Option<audio::lab::Clip>,
    report: Option<Report>,
    pending: Option<Receiver<Report>>,
}

impl Lab {
    fn remember(&mut self, take: &audio::Take) {
        if self.enabled {
            self.report = None;
            self.pending = None;
            self.clip = Some(audio::lab::Clip::from_take(take));
        }
    }
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.report = Some(match rx.try_recv() {
            Ok(report) => report,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Report::Message("Labor unterbrochen"),
        });
        self.pending = None;
        true
    }
}

#[derive(Default)]
struct State {
    history: history::History,
    tray: std::sync::Weak<rune::Tray>,
    app_handle: Option<rune::AppHandle<State>>,
    last_navigation: (usize, usize),
    desktop: controls::Desktop,
    battery_kind: battery::Kind,
    battery_menu: bool,
    lab_audio: Lab,
    envelope: std::collections::VecDeque<u16>,
    capture_twin: Option<monitor::Twin>,
    debug: bool,
    raw: bool,
    attachment: Option<std::path::PathBuf>,
    standby: Option<UsbSession>,
    transport: std::sync::Arc<std::sync::atomic::AtomicU8>,
    continuous_slot: Option<usize>,
    continuous_double: bool,
    usb_retry_at: Option<std::time::Instant>,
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
    fn set_language(&mut self, lang: Language) {
        if lang.save().is_err() {
            self.message = "Sprache nicht gespeichert".into();
            return;
        }
        self.desktop.language = lang;
        if self.message == "Sprache nicht gespeichert" {
            self.message.clear();
        }
        if let Some(tray) = self.tray.upgrade() {
            tray.set_menu(tray_menu(lang, self.background.permitted));
        }
    }

    fn refresh_permission(&mut self) {
        if cfg!(test) {
            return;
        }
        let permitted = focus::trusted();
        if self.background.permitted != permitted {
            self.background.permitted = permitted;
            if let Some(tray) = self.tray.upgrade() {
                tray.set_menu(tray_menu(self.desktop.language, permitted));
            }
        }
    }

    fn lab_action(&mut self, key: &str) {
        if !self.lab() && !(key == "p" && self.desktop.page == 4) {
            return;
        }
        let lab = &mut self.lab_audio;
        if key == "v" || key == "w" {
            lab.playback_view = true;
            self.desktop.signal = false;
        }
        if key == "p" {
            *lab = Lab {
                enabled: !lab.enabled,
                ..Default::default()
            };
            return;
        }
        if lab.pending.is_some() {
            return;
        }
        if key == "esc" {
            lab.report = None;
            return;
        }
        let Some(clip) = lab.clip.clone() else { return };
        let export = key == "w";
        let gain = lab.gain;
        let (tx, rx) = mpsc::channel();
        lab.pending = Some(rx);
        lab.report = Some(Report::Message(if export {
            "Sichere WAV …"
        } else {
            "Vergleiche Original und Kopie …"
        }));
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let report = if export {
                clip.export()
            } else {
                clip.compare(gain)
            };
            let _ = tx.send(report);
            if let Some(wake) = wake {
                wake();
            }
        });
    }
    fn toggle_mode(&mut self, raw: bool) {
        if !(matches!(self.phase, Phase::Idle) || (!raw && matches!(self.phase, Phase::Draft(..))))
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
    fn select_local_draft(&mut self) {
        if matches!(self.phase, Phase::Idle | Phase::Draft(..) | Phase::Loading) {
            self.background.local();
        }
    }
    fn restored_draft(&mut self, target: Target) -> Phase {
        self.previous_draft
            .take()
            .map_or(Phase::Idle, |body| Phase::Draft(target, body))
    }
    fn stop_usb(&mut self) {
        if let Phase::Usb(target, _) = &self.phase {
            self.background.cancel();
            self.phase = self.restored_draft(target.clone());
        }
    }
    fn sync_grip(&mut self) -> bool {
        let external = self.background.external();
        if (!self.background.hidden && self.desktop.page == 1 && self.desktop.test)
            || self.history.retry.is_some()
            || self.background.replaying()
            || self.background.suspended()
            || (self.raw && (external || self.desktop.page != 0))
            || !matches!(self.phase, Phase::Idle | Phase::Draft(..))
            || self.attachment.is_some()
        {
            return self.standby.take().is_some();
        }
        if self.standby.is_some() {
            return self.poll_standby();
        }
        let Some(panel) = self.sensors.as_ref().filter(|p| p.twin().is_some()) else {
            self.usb_retry_at = None;
            return false;
        };
        if self
            .usb_retry_at
            .is_some_and(|at| std::time::Instant::now() < at)
        {
            return false;
        }
        self.usb_retry_at = None;
        let cancel = std::sync::Arc::default();
        self.transport = Default::default();
        self.continuous_slot = None;
        self.continuous_double = false;
        match panel.request(
            std::sync::Arc::clone(&cancel),
            self.debug,
            self.transport.clone(),
            &self.desktop,
            self.raw,
            self.history.root.clone().filter(|_| !self.raw),
        ) {
            Ok(events) => {
                self.standby = Some(UsbSession {
                    events,
                    cancel,
                    ready: false,
                    active: false,
                });
            }
            Err(e) => {
                self.defer_usb_retry();
                self.message = e.into();
            }
        }
        true
    }
    fn defer_usb_retry(&mut self) {
        // Standby still receives sensor wakes. Re-arm only after a fresh
        // released-grip sample in capture::run, never replay the failed take.
        self.usb_retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
    }
    fn poll_standby(&mut self) -> bool {
        let Some(session) = self.standby.as_mut() else {
            return false;
        };
        match session.events.try_recv() {
            Ok(monitor::Capture::Ready) => session.ready = true,
            Ok(monitor::Capture::Started(id)) => {
                session.active = true;
                self.history.stop();
                self.background.diagnostics = self.debug.then(Vec::new);
                self.background.trace_log =
                    diagnostics::Trace::new(self.history.root.as_deref().filter(|_| !self.raw), id);
                if !self.raw && self.background.has_external_target() {
                    self.refresh_permission();
                    self.background.begin(self.desktop.language);
                } else if let Some(log) = &self.background.trace_log {
                    log.record(diagnostics::Event::Start {
                        app: diagnostics::App::from_bundle_name("Walkie"),
                        remembered: false,
                    });
                }
                self.envelope.clear();
                self.desktop.select_draft = false;
                self.capture_twin = None;
                let target = if let Phase::Draft(target, body) = std::mem::take(&mut self.phase) {
                    self.previous_draft = Some(body);
                    target
                } else if self.background.in_progress() {
                    Target::preview()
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
                self.defer_usb_retry();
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
                Ok(monitor::Capture::Started(_)) => session.active = true,
                Ok(monitor::Capture::Level(peak, twin)) => {
                    self.background.peak(peak);
                    if self.envelope.len() == 52 {
                        self.envelope.pop_front();
                    }
                    self.envelope.push_back(peak);
                    self.capture_twin = Some(twin);
                }
                Ok(monitor::Capture::Finished(Ok(take))) => {
                    if take.history.review {
                        self.background.hold_for_review();
                    }
                    self.background.transcribing(self.desktop.language);
                    if self.raw {
                        self.lab_audio.clip = None;
                        self.lab_audio.pending = None;
                        self.lab_audio.report = None;
                    } else {
                        self.lab_audio.remember(&take);
                    }
                    self.phase = Phase::Transcribing(target.clone());
                    if !self.raw {
                        self.desktop.lights.flash(3);
                    }
                    #[cfg(not(test))]
                    {
                        let raw = self.raw;
                        let mut take = take;
                        take.history.target = if self.background.in_progress() {
                            self.background.target_name.clone()
                        } else {
                            "Walkie".into()
                        };
                        let root = self.history.root.clone();
                        self.work(move || history::Entry::process(take, raw, root));
                    }
                    #[cfg(test)]
                    self.work(move || {
                        assert!(!take.pcm.is_empty());
                        usb_result(Ok("USB Test".into()))
                    });
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                other => {
                    let reason = match other {
                        Ok(monitor::Capture::Finished(Err(e))) => e,
                        _ => "USB getrennt",
                    };
                    let before = self.history.rows.first().map(|e| e.id);
                    if let Some(log) = self.background.trace_log.take() {
                        log.record(diagnostics::Event::Result {
                            outcome: Outcome::UsbError,
                            reason: Some(diagnostics::reason(reason)),
                        });
                    }
                    self.history.reload();
                    let recovered = self.history.rows.first().is_some_and(|e| {
                        Some(e.id) != before && e.audio && e.status == "Unterbrochen"
                    });
                    self.background.usb_error(
                        self.desktop.language,
                        if recovered {
                            "Aufnahme gerettet · Verlauf"
                        } else {
                            reason
                        },
                    );
                    if reason == "Kein USB-Ton · Griff halten" {
                        self.desktop.lights.flash(5);
                    }
                    self.message = reason.into();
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
        if matches!(self.phase, Phase::Usb(..))
            && let Some(sample) = self.capture_twin
        {
            live = sample;
        }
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
            if !cfg!(test) {
                self.battery_kind = battery::Kind::load();
            }
            self.sensors = Some(monitor::Panel::open(self.wake.clone()));
        }
    }
    fn hide_window(&mut self) {
        self.history.stop();
        if self.background.hidden {
            return;
        }
        self.background.hidden = true;
        self.lab_audio = Lab::default();
        if self.debug {
            self.standby = None;
        }
        self.debug = false;
        self.usb_retry_at = None;
        self.stop_usb();
        self.navigate(0);
        self.held.clear();
        self.release();
        self.sync_grip();
    }
    fn show_window(&mut self) {
        self.background.hidden = false;
        self.background.invalidate();
        self.refresh_permission();
        self.connect();
        self.sync_grip();
    }
    fn toggle_monitor(&mut self) {
        self.toggle_panel(false);
    }
    fn lab(&self) -> bool {
        self.monitor && self.sensors.as_ref().is_some_and(monitor::Panel::in_lab)
    }
    fn toggle_panel(&mut self, lab: bool) {
        if self.monitor
            || matches!(self.phase, Phase::Idle | Phase::Loading)
            || lab && matches!(self.phase, Phase::Draft(..))
        {
            self.connect();
            self.monitor = !self.monitor || self.lab() != lab;
            self.desktop.page = if !self.monitor {
                0
            } else if lab {
                2
            } else {
                3
            };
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
            // Even a panicking worker must wake the otherwise idle Rune window.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .unwrap_or(ResultEvent::Interrupted);
            let _ = tx.send(result);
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
        #[cfg(not(test))]
        let event = match event {
            ResultEvent::Archived(entry, done, saved) => {
                if !saved {
                    self.history.note = "Verlauf · Speicher prüfen".into();
                }
                self.history.active = Some(*entry);
                ResultEvent::Usb(done)
            }
            event => event,
        };
        if matches!(event, ResultEvent::Interrupted) {
            if let Some(log) = self.background.trace_log.take() {
                log.record(diagnostics::Event::Result {
                    outcome: Outcome::Interrupted,
                    reason: None,
                });
            }
            self.history.reload();
            self.background.cancel();
            self.message = "Vorgang unterbrochen".into();
            self.phase = match std::mem::take(&mut self.phase) {
                Phase::Sending(target, body) => {
                    self.message = "Versand unklar · OpenCode vor erneutem Senden prüfen".into();
                    Phase::Draft(target, body)
                }
                Phase::Transcribing(target) => self.restored_draft(target),
                Phase::Loading => Phase::Idle,
                other => other,
            };
            return;
        }
        if let ResultEvent::Usb(done) = event {
            if let Some(done) = self.background.defer_delivery(done) {
                self.complete_usb(done);
            }
            return;
        }
        self.finish_job(event);
    }
    fn complete_usb(&mut self, done: audio::Completed) {
        let recovery = self.background.recovery.len();
        let outcome = match &done.output {
            audio::Output::Raw(Ok(_), _) => Outcome::RawSaved,
            audio::Output::Transcript(Ok(t)) if !t.trim().is_empty() => {
                if self.background.live_paste() {
                    Outcome::Shortcut
                } else if self.background.in_progress() {
                    Outcome::Inserted
                } else {
                    Outcome::LocalDraft
                }
            }
            _ => Outcome::NoOutput,
        };
        self.finish_usb(done.output);
        let diagnostics = self.background.diagnostics.take().unwrap_or_default();
        let outcome = if self.background.recovery.len() > recovery {
            Outcome::Recovery
        } else {
            outcome
        };
        let status = match outcome {
            Outcome::Shortcut => "⌘V ausgelöst",
            Outcome::Recovery => "Entwurf",
            Outcome::LocalDraft => "Lokal",
            Outcome::Inserted => "Eingefügt",
            _ => "Nicht transkribiert",
        };
        if outcome == Outcome::LocalDraft
            && self
                .history
                .active
                .as_ref()
                .is_some_and(|entry| entry.review)
        {
            self.message = history::REVIEW.into();
        }
        if let Some(log) = self.background.trace_log.take() {
            log.record(diagnostics::Event::Result {
                outcome,
                reason: matches!(outcome, Outcome::Recovery | Outcome::NoOutput)
                    .then(|| diagnostics::reason(&self.message)),
            });
        }
        self.history.finish(
            status,
            if matches!(outcome, Outcome::Recovery | Outcome::NoOutput) {
                &self.message
            } else {
                ""
            },
        );
        if done.debug_failed
            || done.led_log.is_some_and(|file| {
                !self
                    .sensors
                    .as_ref()
                    .is_some_and(|p| p.finish_led_log(file, outcome.debug_name(), &diagnostics))
            })
        {
            if !self.message.is_empty() {
                self.message.push('\n');
            }
            self.message
                .push_str("Debug-Datei unvollständig · Speicher prüfen");
        }
    }
    fn finish_usb(&mut self, output: audio::Output) {
        let Phase::Transcribing(target) = &self.phase else {
            return;
        };
        // A background take is independent of the visible draft and its frozen
        // agent destination, even if the window reopened while Hex was busy.
        if self.background.in_progress() {
            self.background
                .finish(output, &mut self.desktop, &mut self.message);
            self.phase = self.restored_draft(target.clone());
            self.sync_grip();
            return;
        }
        self.phase = match output {
            audio::Output::Transcript(result) => {
                let mut body = self.previous_draft.take().unwrap_or_default();
                match result {
                    Ok(text) if !text.trim().is_empty() => {
                        self.desktop.last = text.trim().to_owned();
                        self.desktop.undo = Some(body.clone());
                        if !body.is_empty() {
                            body.push(' ');
                        }
                        body.push_str(text.trim());
                        self.message.clear();
                    }
                    _ => {
                        self.message = result
                            .err()
                            .unwrap_or_else(|| "Keine Sprache erkannt".into());
                    }
                };
                if body.is_empty() {
                    Phase::Idle
                } else {
                    Phase::Draft(target.clone(), body)
                }
            }
            audio::Output::Raw(Ok(path), warning) => {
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
                Phase::Draft(target.clone(), name)
            }
            audio::Output::Raw(Err(e), _) => {
                self.message = e;
                Phase::Idle
            }
        };
        self.sync_grip();
    }
    fn finish_job(&mut self, event: ResultEvent) {
        if let ResultEvent::Transcript(result) = &event
            && matches!(self.phase, Phase::Transcribing(_))
        {
            self.history.native(result);
        }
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
                self.desktop.last = body.clone();
                self.desktop.undo = Some(String::new());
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
            self.history.hex_duration = self
                .history
                .hex_started
                .take()
                .map_or(0., |start| start.elapsed().as_secs_f64());
            self.phase = Phase::Transcribing(target);
            self.work(move || ResultEvent::Transcript(recording.finish()));
        }
    }

    fn down(&mut self, event: &KeyEvent) -> bool {
        if self.history.retry.is_some() || self.background.replaying() {
            return false;
        }
        if event.mods != Default::default() {
            return false;
        }
        let key = match &event.key {
            Key::Text(s) if self.lab() && matches!(s.as_str(), "p" | "v" | "w") => s.as_str(),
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
        if key == "esc" && self.desktop.menu != 0 {
            self.desktop.menu = 0;
            return true;
        }
        if key == "esc" && matches!(self.phase, Phase::Usb(..)) {
            self.stop_usb();
            return true;
        }
        if matches!(self.desktop.page, 1 | 4 | 5 | 6) {
            if key == "esc" {
                self.navigate(0);
            }
            return true;
        }
        if self.lab()
            && (matches!(key, "p" | "v" | "w")
                || key == "esc"
                    && self.lab_audio.report.is_some()
                    && self.lab_audio.pending.is_none())
        {
            self.lab_action(key);
            return true;
        }
        if matches!(key, "b" | "r") {
            self.toggle_mode(key == "r");
            return true;
        }
        if matches!(key, "m" | "l" | " " | "a") && matches!(self.phase, Phase::Idle)
            || matches!(key, "d" | "esc") && matches!(self.phase, Phase::Draft(..))
        {
            self.standby = None;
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
                    Ok(r) => {
                        self.history.hex_started = Some(std::time::Instant::now());
                        self.phase = Phase::Recording(target, r)
                    }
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

mod ui;
use ui::*;
const DEFAULT_SIZE: (f32, f32) = (766., 560.);

fn app() -> AppSpec<State> {
    AppSpec {
        scenes: &[
            ("indicator-states", |s| s.desktop.page = 7),
            ("indicator-transition", |s| s.desktop.page = 8),
            ("control", |s| s.desktop.page = 1),
            ("desktop", |s| {
                let mut panel = monitor::Panel::open(None);
                panel.battery.update(2678, battery::Kind::Unknown);
                s.sensors = Some(panel);
                s.phase = Phase::Idle;
            }),
            ("history-en", |s| {
                s.desktop.page = 6;
                s.desktop.language = Language::English;
                s.history = history::History::demo();
            }),
            ("history", |s| {
                s.desktop.page = 6;
                s.history = history::History::demo();
            }),
            ("settings", |s| s.desktop.page = 4),
            ("leds", |s| s.desktop.page = 5),
            ("recovery", |s| {
                s.background.recovery = "Der erste Satz.\nDer zweite Satz.".into();
                s.message = focus::CHANGED.into();
                s.phase = Phase::Draft(Target::preview(), "Ein anderer Entwurf.".into());
            }),
            ("sensors-demo", |s| {
                s.sensors = Some(monitor::Panel::demo());
                s.sensors.as_mut().unwrap().set_lab(false);
                s.monitor = true;
                s.desktop.page = 3;
            }),
            ("gain-demo", |s| {
                s.sensors = Some(monitor::Panel::demo());
                s.monitor = true;
                s.desktop.page = 2;
                s.desktop.signal = true;
                s.lab_audio.playback_view = true;
            }),
            ("held-s", |s| s.held.push(Key::Text("s".into()))),
            ("open-mic", |s| s.covers_off = [true, true]),
            ("battery-demo", |s| {
                let mut panel = monitor::Panel::open(None);
                panel.battery.update(2678, battery::Kind::Unknown);
                s.sensors = Some(panel);
                s.battery_menu = true;
            }),
            ("lab-demo", |s| {
                s.desktop.page = 2;
                s.monitor = true;
                s.sensors = Some(monitor::Panel::demo());
            }),
        ],
        setup: Some(|s: &mut State, wake| {
            s.wake = Some(wake);
            if !cfg!(test) && !std::env::args().skip(1).any(|a| a.starts_with("--")) {
                s.desktop.load();
                s.history.open();
                s.desktop.language = Language::load();
                s.background.style = indicator::Style::load();
                // An accessory app may launch behind another app without ever
                // receiving a focus-loss event. Wait for a native focus gain.
                s.background.unfocused = true;
                s.background.permitted = focus::trusted();
                s.connect();
            }
            if !cfg!(test) && std::env::var("WALKIE_MONITOR").as_deref() == Ok("1") {
                s.toggle_monitor();
            }
            if !std::env::args().any(|a| a == "--scene") {
                s.reload();
            }
        }),
        poll: Some(|s, now, tx| {
            background::poll(s, tx);
            let idle = !s.history_busy();
            let history_change = s.history.poll(tx, idle);
            let preview = s.desktop.indicator_picker && s.desktop.page == 4
                || s.desktop.page == 5 && !s.desktop.lights.paused && !s.background.hidden;
            if preview {
                s.desktop.preview_tick = (now / 0.034) as u32;
                tx.wake_after_key(rune::WakeKey::new(73), std::time::Duration::from_millis(34));
            }
            let usb_change = s.poll_usb();
            s.update_lights(now);
            let sensors = s
                .sensors
                .as_mut()
                .is_some_and(|p| p.poll(s.monitor, s.battery_kind));
            let lab_change = s.lab_audio.poll();
            let test_change = s.side_buttons(tx, std::time::Instant::now());
            // Sensor, USB and worker events can share a commit with navigation.
            // Only ordinary data refreshes should bypass the tab transition.
            let navigation = (s.desktop.page, s.desktop.menu);
            let navigating = navigation != s.last_navigation;
            s.last_navigation = navigation;
            let sensor_change = s.sync_grip()
                || sensors
                || usb_change
                || lab_change
                || test_change
                || preview
                || history_change;
            if navigating {
                tx.animated();
            } else if sensor_change {
                tx.instant();
            }
            if let Some(rx) = &s.pending {
                let event = match rx.try_recv() {
                    Ok(event) => event,
                    Err(mpsc::TryRecvError::Disconnected) => ResultEvent::Interrupted,
                    Err(mpsc::TryRecvError::Empty) => return sensor_change,
                };
                s.pending = None;
                s.complete(event);
                s.update_lights(now);
                background::poll(s, tx);
                if !navigating {
                    tx.instant();
                }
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

fn tray_menu(lang: Language, permitted: bool) -> Vec<rune::TrayItem> {
    use rune::TrayItem;
    vec![
        TrayItem::action("open", lang.text("Walkie öffnen")),
        TrayItem::action("reset", lang.text("Standardgröße · 766 × 560")),
        TrayItem::action("hide", lang.text("Hintergrunddiktat")),
        TrayItem::action(
            "permission",
            lang.text(if permitted {
                "Bedienungshilfen · erlaubt"
            } else {
                "Bedienungshilfen für Walkie erlauben"
            }),
        )
        .enabled(!permitted),
        TrayItem::Separator,
        TrayItem::action("quit", lang.text("Walkie beenden")),
    ]
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--diagnostics") {
        match diagnostics::summary() {
            Ok(report) => print!("{report}"),
            Err(_) => {
                eprintln!("Walkie: cannot read local diagnostics");
                std::process::exit(1);
            }
        }
        return;
    }
    use rune::{Tray, TrayEvent, TraySpec};
    let app = rune::App::new(app()).window_options(
        rune::WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .resizable(true)
            .min_size((620., 520.))
            .max_size((1120., 960.))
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
        .menu(tray_menu(Language::load(), focus::trusted()));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => {
            handle.open();
            handle.update(|s, _| s.show_window())
        }
        TrayEvent::MenuOpened => handle.update(|s, _| s.refresh_permission()),
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => {
                handle.open();
                handle.update(|s, _| s.show_window())
            }
            "reset" => {
                handle.open();
                handle.update(|s, _| s.show_window());
                if let Some(w) = window.lock().unwrap().as_ref() {
                    w.resize_instant(DEFAULT_SIZE);
                }
            }
            "hide" => {
                handle.update(|s, _| s.hide_window());
                handle.hide()
            }
            "permission" => handle.update(|s, _| {
                focus::request_permission();
                s.refresh_permission();
            }),
            "quit" => handle.update(|s, tx| {
                paste::poll(tx, true);
                if let Some(panel) = &s.sensors {
                    panel.lights(None, 0, false);
                }
                // Give the RAM reader a chance to restore the mic before the
                // process exits, including a grip racing the tray command.
                let session = match &s.phase {
                    Phase::Usb(_, session) => Some(session),
                    _ => s.standby.as_ref(),
                };
                if let Some(session) = session {
                    session
                        .cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    let start = std::time::Instant::now();
                    while let Some(left) =
                        std::time::Duration::from_secs(2).checked_sub(start.elapsed())
                    {
                        match session.events.recv_timeout(left) {
                            Ok(monitor::Capture::Finished(_)) | Err(_) => break,
                            _ => {}
                        }
                    }
                }
                if let Some(panel) = s.sensors.take() {
                    panel.shutdown();
                }
                tx.quit();
            }),
            _ => {}
        },
        _ => {}
    });
    match tray {
        Ok(tray) => {
            let tray = std::sync::Arc::new(tray);
            let weak = std::sync::Arc::downgrade(&tray);
            let hidden = focus::trusted();
            let handle = app.handle();
            app.handle().update(move |s, _| {
                s.tray = weak;
                s.app_handle = Some(handle);
                s.background.hidden = hidden;
            });
            let app = if hidden { app.windowless() } else { app };
            app.accessory()
                .keep_running()
                .on_reopen(|s, _, _| {
                    if let Some(handle) = &s.app_handle {
                        handle.open();
                        s.show_window();
                        return true;
                    }
                    false
                })
                .on_close(|s, tx| {
                    s.hide_window();
                    background::poll(s, tx);
                })
                .run()
        }
        Err(e) => {
            eprintln!("Menüleiste nicht verfügbar: {e}");
            app.run();
        }
    }
}

#[cfg(test)]
mod tests;
