use super::{Key, KeyEvent, Language, Phase, State, audio, controls, focus, indicator};
use crate::diagnostics::{self, App as TargetApp, Event, Trace};
#[cfg(test)]
pub(super) use crate::tests::Field;
#[cfg(not(test))]
pub(super) use focus::Field;
use indicator::{Indicator, Mode};
use rune::{
    App, DisplayTarget, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec,
    ScreenEdge, ShortcutPhase,
};
use std::time::{Duration, Instant};
struct Receipt {
    field: Field,
    units: usize,
    next: Instant,
    end: Instant,
    log: Option<Trace>,
}
impl Receipt {
    fn finish(&mut self, confirmed: bool, reason: &'static str) {
        if let Some(log) = self.log.take() {
            log.record(Event::Receipt { confirmed, reason });
        }
    }
}

const SHORTCUT: &str = "ctrl+alt+shift+r";

#[derive(Default)]
pub(super) struct Background {
    pub(super) diagnostics: Option<Vec<serde_json::Value>>,
    #[cfg(not(test))]
    editor: focus::EditorWatch,
    remembered: Option<Result<Field, &'static str>>,
    using_memory: bool,
    replay: Option<(u64, Field, Instant)>,
    unavailable_since: Option<Instant>,
    #[cfg(not(test))]
    pub target_name: String,
    activation: Option<(Instant, audio::Completed)>,
    undo: Option<(Field, String)>,
    pub style: indicator::Style,
    indicator: Option<OverlayHandle<Indicator>>,
    clear_at: Option<Instant>,
    receipt: Option<Receipt>,
    pub trace_log: Option<Trace>,
    shortcut_processing: bool,
    pub(super) active: bool,
    pub(super) hidden: bool,
    pub(super) unfocused: bool,
    pub(super) recovery: String,
    pub(super) permitted: bool,
    sleeping: bool,
    locked: bool,
    inactive: bool,
    next_check: Option<Instant>,
    // None means the take belongs to the window. An error is a background
    // take with no safe destination and must never fall through to Send.
    destination: Option<Result<Field, &'static str>>,
}

impl Background {
    pub fn live_paste(&self) -> bool {
        matches!(&self.destination,Some(Ok(field)) if field.shortcut_only())
    }
    pub fn replaying(&self) -> bool {
        self.replay.is_some()
    }
    pub fn replay(&mut self, id: u64) -> Result<(), &'static str> {
        if self.suspended() || self.in_progress() || self.replaying() {
            return Err(focus::CHANGED);
        }
        let field = self
            .remembered
            .as_ref()
            .ok_or(focus::UNSUPPORTED)?
            .as_ref()
            .map_err(|e| *e)?
            .revalidate()?;
        field.activate()?;
        self.replay = Some((id, field, Instant::now() + Duration::from_millis(500)));
        Ok(())
    }
    pub fn replay_label(&self) -> Option<String> {
        let field = self.remembered.as_ref()?.as_ref().ok()?;
        #[cfg(not(test))]
        {
            Some(field.app_name())
        }
        #[cfg(test)]
        {
            let _ = field;
            Some("Fixture".into())
        }
    }
    #[cfg(not(test))]
    fn target_label(&self) -> String {
        self.destination
            .as_ref()
            .and_then(|d| d.as_ref().ok())
            .map(Field::app_name)
            .unwrap_or_else(focus::front_name)
    }
    pub fn hold_for_review(&mut self) {
        if self.in_progress() {
            self.destination = Some(Err(crate::history::REVIEW));
        }
    }
    fn trace(&mut self, stage: &'static str, error: Option<&str>) {
        self.trace_field(stage, error, None);
    }
    fn trace_field(&mut self, stage: &'static str, error: Option<&str>, field: Option<&Field>) {
        if let (Some(log), Some(error)) = (&self.trace_log, error) {
            log.record(Event::Blocked {
                stage,
                reason: diagnostics::reason(error),
                ax: if error == focus::UNSUPPORTED || error == focus::PERMISSION {
                    focus::ax_stage()
                } else {
                    None
                },
            });
        }
        let Some(rows) = &mut self.diagnostics else {
            return;
        };
        let target = field
            .or_else(|| self.destination.as_ref().and_then(|d| d.as_ref().ok()))
            .or_else(|| {
                self.remembered
                    .as_ref()
                    .filter(|_| self.using_memory)
                    .and_then(|d| d.as_ref().ok())
            });
        #[cfg(not(test))]
        let context = focus::diagnostic(target);
        #[cfg(test)]
        let context = target.map(|_| "fixture");
        rows.push(serde_json::json!({"unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),"stage":stage,"error":error,"remembered":self.using_memory,"context":context}));
    }
    // macOS completes activation on the main run loop. Keep the take frozen
    // until the editor is frontmost or the bounded activation window expires.
    pub fn defer_delivery(&mut self, done: audio::Completed) -> Option<audio::Completed> {
        if self.using_memory
            && matches!(&done.output,audio::Output::Transcript(Ok(text)) if !text.trim().is_empty())
            && let Some(Ok(field)) = &self.destination
            && !field.frontmost()
        {
            match field.activate() {
                Ok(()) => {
                    self.activation = Some((Instant::now() + Duration::from_millis(500), done));
                    return None;
                }
                Err(reason) => {
                    self.trace("activation", Some(reason));
                    self.destination = Some(Err(reason));
                }
            }
        }
        Some(done)
    }
    // A failed or uncertain write must never leave White pointing at an
    // earlier transcript. Both grip and Paste Last use the same receipt.
    fn insert_transcript(
        &mut self,
        destination: Result<Field, &'static str>,
        text: &str,
    ) -> Result<(), &'static str> {
        self.undo = None;
        let mut field = destination?;
        let prepared = field.prepare_delivery();
        self.trace_field("prepare", prepared.as_ref().err().copied(), Some(&field));
        prepared?;
        #[cfg(not(test))]
        if let Some(log) = &self.trace_log {
            log.record(field.method(text));
        }
        let result = field.insert(text, self.trace_log.as_ref());
        self.trace_field("insert", result.as_ref().err().copied(), Some(&field));
        result?;
        if self.using_memory {
            self.remembered = Some(field.after_insert());
        }
        if field.shortcut_only() {
            let now = Instant::now();
            self.receipt = Some(Receipt {
                field,
                units: text.encode_utf16().count(),
                log: self.trace_log.clone(),
                next: now + Duration::from_millis(55),
                end: now + Duration::from_millis(390),
            });
        } else {
            self.undo = Some((field, text.to_owned()));
        }
        Ok(())
    }

    pub fn button(&mut self, action: usize, target: Option<Field>, desktop: &controls::Desktop) {
        let result = (|| {
            let target = target.ok_or(focus::UNSUPPORTED)?;
            target.check()?;
            match action {
                1 => {
                    let (before, text) = self.undo.take().ok_or(focus::CHANGED)?;
                    before.undo(&text)
                }
                2 | 3 | 7 => {
                    let text = match action {
                        2 => desktop.last.as_str(),
                        3 => "\n",
                        _ => " ",
                    };
                    if text.is_empty() {
                        return Err("Noch kein Transkript");
                    }
                    let field = Field::capture()?;
                    target.check()?;
                    if action == 2 {
                        self.insert_transcript(Ok(field), text)
                    } else {
                        field.insert(text, None)
                    }
                }
                _ => {
                    target.key(action)?;
                    if action == 0 {
                        self.undo = None;
                    }
                    Ok(())
                }
            }
        })();
        if let Err(reason) = result
            && !self.in_progress()
        {
            let notice = match reason {
                focus::UNCONFIRMED | crate::paste::BUSY => reason,
                _ => "Aktion nicht verfügbar",
            };
            self.show(desktop.language, Mode::Notice(notice));
        }
    }
    pub fn external(&self) -> bool {
        self.hidden || self.unfocused
    }

    pub fn suspended(&self) -> bool {
        self.sleeping || self.locked || self.inactive
    }

    fn show(&mut self, lang: Language, mode: Mode) {
        if let Some(mut pending) = self.receipt.take() {
            pending.finish(false, "interrupted");
        }
        self.clear_at = match mode {
            Mode::Inserted | Mode::Posted => Some(Instant::now() + Duration::from_millis(360)),
            Mode::Notice(_) => Some(Instant::now() + Duration::from_millis(750)),
            _ => None,
        };
        let style = self.style;
        if let Some(hud) = &self.indicator {
            let placement = match mode {
                Mode::Recording => Some(crate::notch::position(style.width())),
                Mode::Notice(_) => Some(crate::notch::position(style.width())),
                _ => None,
            };
            if let Some(current) = placement {
                hud.set_placement(current.map(|(rect, _)| rect));
            }
            hud.update(move |s, tx| {
                if let Some(current) = placement {
                    s.docked = current.is_some_and(|(_, dock)| dock);
                }
                if mode == Mode::Recording {
                    s.style = style;
                }
                s.set(mode, lang);
                tx.wake_after(Duration::ZERO);
            });
            if mode == Mode::Recording {
                hud.fade_in(Duration::from_millis(85));
            } else {
                hud.show();
            }
        }
    }

    pub fn peak(&self, peak: u16) {
        if self.in_progress()
            && let Some(hud) = &self.indicator
        {
            hud.update(move |s, _| s.peak(peak));
        }
    }

    fn close_indicator(&self) {
        if let Some(hud) = &self.indicator {
            hud.update(|s, tx| {
                s.close();
                tx.wake_after(Duration::ZERO);
            });
            hud.fade_out(indicator::EXIT);
        }
    }

    pub fn local(&mut self) {
        self.remembered = None;
        #[cfg(not(test))]
        {
            self.editor = Default::default();
        }
    }
    pub fn has_external_target(&self) -> bool {
        self.external() || self.remembered.is_some()
    }
    #[cfg(test)]
    pub fn remember_fixture(&mut self) {
        self.remembered = Some(Field::capture());
    }
    pub fn begin(&mut self, lang: Language) {
        self.unavailable_since = None;
        self.using_memory = !self.external();
        self.destination = if self.using_memory {
            self.remembered.as_ref().map(|saved| match saved {
                Ok(field) => field.revalidate(),
                Err(reason) => Err(*reason),
            })
        } else {
            Some(Field::dictation())
        };
        #[cfg(not(test))]
        {
            self.target_name = self.target_label();
            if let Some(log) = &self.trace_log {
                log.record(Event::Start {
                    app: TargetApp::from_bundle_name(&self.target_name),
                    remembered: self.using_memory,
                });
            }
        }
        self.trace(
            "capture",
            self.destination
                .as_ref()
                .and_then(|d| d.as_ref().err().copied()),
        );
        self.check_focus();
        self.next_check = None;
        self.show(lang, Mode::Recording);
    }

    pub fn in_progress(&self) -> bool {
        self.destination.is_some()
    }

    pub fn invalidate(&mut self) {
        if matches!(self.destination, Some(Ok(_))) {
            self.trace("focus_or_session_event", Some(focus::CHANGED));
            self.destination = Some(Err(focus::CHANGED));
        }
    }

    fn check_focus(&mut self) {
        if let Some(Ok(field)) = &self.destination {
            let Err(reason) = field.check() else {
                self.unavailable_since = None;
                return;
            };
            // T3 may briefly omit its AX editor while refreshing. Only wait
            // for the original object. Never substitute a different field.
            if reason == focus::UNSUPPORTED && field.frontmost() {
                if self.unavailable_since.is_none() {
                    self.trace("field_unavailable", Some(reason));
                }
                if self
                    .unavailable_since
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    < Duration::from_millis(400)
                {
                    return;
                }
            }
            self.trace("focus_check", Some(reason));
            self.destination = Some(Err(reason));
        }
    }

    pub fn transcribing(&mut self, lang: Language) {
        if self.in_progress() {
            self.trace("transcribing", None);
            self.check_focus();
            self.show(lang, Mode::Processing);
        }
    }

    pub fn usb_error(&mut self, lang: Language, reason: &'static str) {
        self.using_memory = false;
        if self.destination.take().is_some() {
            self.show(lang, Mode::Notice(reason));
        }
    }

    pub fn cancel(&mut self) {
        self.diagnostics = None;
        self.using_memory = false;
        if self.destination.take().is_some() {
            self.close_indicator();
        }
    }

    pub fn finish(
        &mut self,
        output: audio::Output,
        desktop: &mut controls::Desktop,
        message: &mut String,
    ) {
        self.trace("before_delivery", None);
        let live = self.live_paste();
        let Some(destination) = self.destination.take() else {
            return;
        };
        let status = match output {
            audio::Output::Transcript(Ok(text)) if !text.trim().is_empty() => {
                let text = text.trim();
                desktop.last = text.to_owned();
                let result = self.insert_transcript(destination, text);
                self.trace("delivery_result", result.as_ref().err().copied());
                self.using_memory = false;
                match result {
                    Ok(()) => {
                        desktop.lights.flash(4);
                        message.clear();
                        if !live {
                            self.show(desktop.language, Mode::Inserted);
                        }
                        return;
                    }
                    Err(reason) => {
                        if !self.recovery.is_empty() {
                            self.recovery.push('\n');
                        }
                        self.recovery.push_str(text);
                        *message = reason.into();
                        match reason {
                            crate::history::REVIEW => crate::history::REVIEW,
                            focus::PERMISSION => "Entwurf · Zugriff fehlt",
                            focus::CHANGED => "Entwurf · Fokus gewechselt",
                            focus::UNSUPPORTED => "Entwurf · Feld nicht unterstützt",
                            focus::NOT_EMPTY => "Entwurf · Feld nicht leer",
                            crate::paste::BUSY => crate::paste::BUSY,
                            _ => focus::UNCONFIRMED,
                        }
                    }
                }
            }
            audio::Output::Transcript(Err(error)) => {
                *message = error;
                match message.as_str() {
                    "USB-Aussetzer · bitte wiederholen" => "USB-Aussetzer · bitte wiederholen",
                    "Zu kurz oder stumm · Regler prüfen" => "Zu kurz oder stumm · Regler prüfen",
                    "Bitte Hex starten" | "Hex konnte nicht gestartet werden" => {
                        "Bitte Hex starten"
                    }
                    m if m.contains("Hex") => "Hex nicht erreichbar · Verlauf",
                    m if m.starts_with("Keine Sprache") => "Keine Sprache erkannt",
                    _ => "Hex-Fehler · Verlauf prüfen",
                }
            }
            _ => {
                *message = "Keine Sprache erkannt".into();
                "Keine Sprache erkannt"
            }
        };
        self.using_memory = false;
        self.show(desktop.language, Mode::Notice(status));
    }
}

pub(super) fn install(mut app: App<State>) -> App<State> {
    let hud = app.overlay(
        OverlaySpec::new("Walkie", indicator::SIZE, indicator::view)
            .edge(ScreenEdge::Top)
            .margin(48.)
            .poll(indicator::poll)
            .options(OverlayOptions {
                display: DisplayTarget::UnderPointer,
                level: rune::OverlayLevel::AboveStatus,
                keys: KeyPolicy::None,
                input: OverlayInput::None,
                ..Default::default()
            }),
        Indicator::default(),
    );
    app.handle()
        .update(move |s, _| s.background.indicator = Some(hud));
    app.on_power(power)
        .on_focus(window_focus)
        .global_shortcut_hold(SHORTCUT, |s, event, tx| {
            shortcut(s, event.phase);
            tx.instant();
        })
}

pub(super) fn window_focus(s: &mut State, focused: bool, _: &mut rune::Tx) {
    s.background.unfocused = !focused;
    if focused {
        s.background.invalidate();
        #[cfg(not(test))]
        if !s.background.suspended()
            && let Some(field) = s.background.editor.handoff()
        {
            s.background.remembered = Some(field);
        }
    }
    s.refresh_permission();
    s.sync_grip();
}

fn power(s: &mut State, event: rune::PowerEvent, tx: &mut rune::Tx) {
    use rune::PowerEvent::*;
    match event {
        WillSleep => s.background.sleeping = true,
        DidWake { user: true } => s.background.sleeping = false,
        ScreenLocked => s.background.locked = true,
        ScreenUnlocked => {
            s.background.locked = false;
            s.background.sleeping = false;
        }
        SessionInactive => s.background.inactive = true,
        SessionActive => s.background.inactive = false,
        _ => return,
    }
    if s.background.suspended() {
        crate::paste::poll(tx, true);
        s.background.undo = None;
        s.background.local();
        s.background.invalidate();
        s.stop_usb();
    }
    s.sync_grip();
}

fn shortcut(s: &mut State, phase: ShortcutPhase) {
    match phase {
        ShortcutPhase::Pressed
            if !s.monitor
                && !s.background.suspended()
                && !s.background.active
                && matches!(s.phase, Phase::Idle) =>
        {
            let space = Key::Text(" ".into());
            if s.held.contains(&space) {
                return;
            }
            s.down(&KeyEvent {
                key: space.clone(),
                mods: Default::default(),
            });
            // Only physical keys belong in the window's repeat filter.
            s.held.retain(|key| key != &space);
            if matches!(s.phase, Phase::Recording(..)) {
                s.background.active = true;
                s.background.show(s.desktop.language, Mode::Recording);
            }
        }
        ShortcutPhase::Released if s.background.active => {
            s.release();
            stop_shortcut(s);
        }
        _ => {}
    }
}

// Also clear the indicator when another stop path ends the recording.
fn stop_shortcut(s: &mut State) {
    if s.background.active && !matches!(s.phase, Phase::Recording(..)) {
        s.background.active = false;
        if matches!(s.phase, Phase::Transcribing(_)) {
            s.background.shortcut_processing = true;
            s.background.show(s.desktop.language, Mode::Processing);
        } else {
            s.background.close_indicator();
        }
    }
    if s.background.shortcut_processing && !matches!(s.phase, Phase::Transcribing(_)) {
        s.background.shortcut_processing = false;
        if matches!(s.phase, Phase::Draft(..)) {
            s.background.close_indicator();
        } else {
            s.background
                .show(s.desktop.language, Mode::Notice("Keine Sprache erkannt"));
        }
    }
}

pub(super) fn poll(s: &mut State, tx: &mut rune::Tx) {
    crate::paste::poll(tx, false);
    if let Some((_, field, deadline)) = &s.background.replay {
        if !s.background.suspended() && !field.frontmost() && Instant::now() < *deadline {
            tx.wake_after(Duration::from_millis(16));
        } else if let Some((id, field, _)) = s.background.replay.take() {
            if let Some(mut e) = s.history.rows.iter().find(|e| e.id == id).cloned() {
                #[cfg(not(test))]
                let app = TargetApp::from_bundle_name(&field.app_name());
                #[cfg(test)]
                let app = TargetApp::from_bundle_name("fixture");
                let attempt = e.begin_replay();
                s.background.trace_log = Trace::new(s.history.root.as_deref(), attempt);
                if let Some(log) = &s.background.trace_log {
                    log.record(Event::Replay { app, original: id });
                }
                let result = if s.background.suspended() || !field.frontmost() {
                    Err(focus::CHANGED)
                } else {
                    s.background.using_memory = true;
                    let result = s.background.insert_transcript(Ok(field), &e.text);
                    s.background.using_memory = false;
                    result
                };
                if let Some(log) = s.background.trace_log.take() {
                    log.record(Event::Result {
                        outcome: if result.is_ok() {
                            diagnostics::Outcome::Inserted
                        } else {
                            diagnostics::Outcome::Recovery
                        },
                        reason: result.err().map(diagnostics::reason),
                    });
                }
                let note = match result {
                    Ok(()) => {
                        s.desktop.last = e.text.clone();
                        s.desktop.lights.flash(4);
                        e.status = "Eingefügt".into();
                        e.error.clear();
                        "Transkript eingefügt"
                    }
                    Err(reason) => {
                        e.error = reason.into();
                        e.status = "Entwurf".into();
                        reason
                    }
                };
                s.history.note = note.into();
                s.history.commit(e);
                s.background.show(
                    s.desktop.language,
                    if result.is_ok() {
                        Mode::Inserted
                    } else {
                        Mode::Notice(note)
                    },
                );
            }
            tx.instant();
        }
    }
    if let Some((deadline, _)) = &s.background.activation {
        if Instant::now() < *deadline
            && matches!(&s.background.destination,Some(Ok(f)) if !f.frontmost())
        {
            tx.wake_after(Duration::from_millis(16));
        } else if let Some((_, done)) = s.background.activation.take() {
            s.complete_usb(done);
            tx.instant();
        }
    }
    #[cfg(not(test))]
    if s.background.external()
        && s.background.permitted
        && !s.raw
        && !s.background.suspended()
        && !s.background.in_progress()
        // Keep the main thread available for the pasteboard provider. Only
        // skip speculative AX lookups, never the checks on a real delivery.
        && !crate::paste::pending()
    {
        s.background.editor.warm();
    }
    stop_shortcut(s);
    // Keep an observed focus change latched even if the user switches back.
    // USB wakes stop while Hex works, so also schedule a hidden-window wake.
    let bg = &mut s.background;
    // Read only: a posted shortcut must never trigger a second insertion.
    if let Some(receipt) = &mut bg.receipt {
        let now = Instant::now();
        if now < receipt.next {
            tx.wake_after(receipt.next - now);
        } else if crate::paste::live_read() && receipt.field.paste_confirmed(receipt.units) {
            receipt.finish(true, "caret_advanced");
            bg.show(s.desktop.language, Mode::Inserted);
        } else if now >= receipt.end || !receipt.field.frontmost() {
            receipt.finish(
                false,
                if now < receipt.end {
                    "focus_changed"
                } else if crate::paste::live_read() {
                    "caret_unverified"
                } else {
                    "no_read_yet"
                },
            );
            bg.show(s.desktop.language, Mode::Posted);
        } else {
            receipt.next = now + Duration::from_millis(70);
            tx.wake_after(Duration::from_millis(70));
        }
    }
    if matches!(bg.destination, Some(Ok(_))) {
        let now = Instant::now();
        if bg.next_check.is_none_or(|at| now >= at) {
            bg.check_focus();
            let interval = Duration::from_millis(100);
            bg.next_check = Some(Instant::now() + interval);
            tx.wake_after(interval);
        }
    }
    if let Some(end) = s.background.clear_at {
        if let Some(delay) = end.checked_duration_since(Instant::now()) {
            tx.wake_after(delay);
        } else {
            s.background.clear_at = None;
            if let Some(hud) = &s.background.indicator {
                hud.fade_out(Duration::from_millis(140));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ShortcutPhase::{Pressed, Released};

    #[test]
    fn locked_screen_blocks_recording_until_the_session_is_active() {
        let mut s = State::default();
        let mut tx = rune::Tx::default();
        use rune::PowerEvent::*;
        power(&mut s, ScreenLocked, &mut tx);
        power(&mut s, SessionInactive, &mut tx);
        power(&mut s, ScreenUnlocked, &mut tx);
        shortcut(&mut s, Pressed);
        assert!(s.background.suspended() && matches!(s.phase, Phase::Idle));
        power(&mut s, SessionActive, &mut tx);
        assert!(!s.background.suspended());
    }

    #[test]
    fn hold_stops_at_draft_and_cannot_replace_it() {
        let mut s = State::default();
        shortcut(&mut s, Pressed);
        shortcut(&mut s, Pressed);
        assert!(s.background.active && s.held.is_empty());
        shortcut(&mut s, Released);
        assert!(!s.background.active);
        assert!(matches!(s.phase, Phase::Transcribing(_)));
        let event = s
            .pending
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        s.complete(event);
        shortcut(&mut s, Pressed);
        shortcut(&mut s, Released);
        assert!(matches!(s.phase, Phase::Draft(_, ref text) if text == "Draft"));
        assert!(s.pending.is_none());
    }

    #[test]
    fn shortcut_cannot_stop_local_space() {
        let mut s = State::default();
        s.down(&KeyEvent {
            key: Key::Text(" ".into()),
            mods: Default::default(),
        });
        shortcut(&mut s, Pressed);
        shortcut(&mut s, Released);
        assert!(matches!(s.phase, Phase::Recording(..)));
        assert!(!s.background.active);
    }
}
