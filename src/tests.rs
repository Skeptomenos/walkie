use super::*;

// Each test worker owns its simulated text field. No Accessibility, clipboard,
// microphone or external application is touched by these tests.
thread_local! {
    static WAITING_FOR_EDITOR:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static FIELD: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static INSERTIONS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static MISSING_RECEIPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BUTTONS: std::cell::RefCell<Vec<usize>> = const {std::cell::RefCell::new(Vec::new())};
}
pub(super) struct Field(u32);
impl Field {
    pub fn paste_confirmed(&self, _: usize) -> bool {
        false
    }
    pub fn dictation() -> Result<Self, &'static str> {
        Self::capture()
    }
    pub fn shortcut_only(&self) -> bool {
        false
    }
    pub fn frontmost(&self) -> bool {
        !WAITING_FOR_EDITOR.get()
    }
    pub fn activate(&self) -> Result<(), &'static str> {
        self.check()
    }
    pub fn prepare_delivery(&mut self) -> Result<(), &'static str> {
        self.check()
    }
    pub fn after_insert(&self) -> Result<Self, &'static str> {
        self.check()?;
        Self::capture()
    }
    pub fn revalidate(&self) -> Result<Self, &'static str> {
        self.after_insert()
    }
    pub fn button_target() -> Result<Self, &'static str> {
        Self::capture()
    }
    pub fn key(&self, action: usize) -> Result<(), &'static str> {
        self.check()?;
        BUTTONS.with_borrow_mut(|log| log.push(action));
        Ok(())
    }
    pub fn undo(&self, text: &str) -> Result<(), &'static str> {
        self.check()?;
        INSERTIONS.with_borrow_mut(|log| {
            if log.last().is_some_and(|s| s == text) {
                log.pop();
                Ok(())
            } else {
                Err(focus::CHANGED)
            }
        })
    }
    pub fn capture() -> Result<Self, &'static str> {
        FIELD.get().map(Self).ok_or(focus::PERMISSION)
    }
    pub fn check(&self) -> Result<(), &'static str> {
        if FIELD.get() == Some(self.0) {
            Ok(())
        } else {
            Err(focus::CHANGED)
        }
    }
    pub fn insert(
        &self,
        text: &str,
        _log: Option<&diagnostics::Trace>,
    ) -> Result<(), &'static str> {
        self.check()?;
        INSERTIONS.with_borrow_mut(|log| log.push(text.to_string()));
        if MISSING_RECEIPT.replace(false) {
            Err(focus::UNCONFIRMED)
        } else {
            Ok(())
        }
    }
}

fn physical(s: &mut State, start: std::time::Instant, ms: u64, slot: Option<usize>) {
    let buttons = [0, 1, 2].map(|i| slot == Some(i));
    if matches!(s.phase, Phase::Usb(..)) {
        s.capture_twin = Some(monitor::Twin {
            buttons,
            ..Default::default()
        });
    } else {
        s.sensors
            .get_or_insert_with(|| monitor::Panel::open(None))
            .simulate_buttons(buttons);
    }
    s.side_buttons(
        &mut rune::Tx::default(),
        start + std::time::Duration::from_millis(ms),
    );
}

#[test]
fn background_button_library_dispatches_only_the_chosen_action() {
    FIELD.set(Some(7));
    let start = std::time::Instant::now();
    for action in 0..12 {
        let mut s = State::default();
        s.desktop.page = 1;
        s.assign(0, action);
        s.desktop.page = 0;
        s.background.hidden = true;
        s.desktop.last = "Hallo".into();
        BUTTONS.take();
        INSERTIONS.take();
        if action == 1 {
            s.background.button(2, Field::capture().ok(), &s.desktop);
        }
        physical(&mut s, start, 0, None);
        physical(&mut s, start, 10, Some(0));
        physical(&mut s, start, 110, None);
        assert!(BUTTONS.take().is_empty());
        physical(&mut s, start, 405, None);
        physical(&mut s, start, 700, None);
        let keys = BUTTONS.take();
        let inserted = INSERTIONS.take();
        match action {
            0 | 4 | 5 | 6 | 8 => assert_eq!(keys, [action]),
            2 => assert_eq!(inserted, ["Hallo"]),
            3 => assert_eq!(inserted, ["\n"]),
            7 => assert_eq!(inserted, [" "]),
            9 => assert_eq!(s.desktop.profile, 1),
            10 => assert_eq!(s.desktop.profile, 4),
            _ => assert!(keys.is_empty() && inserted.is_empty()),
        }
    }
}

#[test]
fn delayed_send_cannot_follow_focus_or_leak_from_double_tap() {
    BUTTONS.take();
    FIELD.set(Some(8));
    let mut s = State::default();
    s.desktop.page = 1;
    s.desktop.gesture = 1;
    s.assign(0, 4);
    s.desktop.page = 0;
    s.background.hidden = true;
    let now = std::time::Instant::now();
    physical(&mut s, now, 0, None);
    physical(&mut s, now, 20, Some(0));
    physical(&mut s, now, 80, None);
    FIELD.set(Some(9));
    physical(&mut s, now, 410, None);
    assert!(BUTTONS.take().is_empty());
    physical(&mut s, now, 600, Some(0));
    physical(&mut s, now, 650, None);
    physical(&mut s, now, 720, Some(0));
    physical(&mut s, now, 790, None);
    physical(&mut s, now, 1200, None);
    assert_eq!(BUTTONS.take(), [4]);
}

#[test]
fn recording_assignment_latches_once_and_grip_does_not_send() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut s = State::default();
    FIELD.set(Some(4));
    BUTTONS.take();
    let _capture = hidden_take(&mut s);
    let now = std::time::Instant::now();
    assert_eq!(s.desktop.latch_mask(), 1);
    physical(&mut s, now, 0, None);
    physical(&mut s, now, 10, Some(0));
    physical(&mut s, now, 65, None);
    physical(&mut s, now, 100, Some(2));
    // The device reports the latch before the release gesture reaches the host.
    s.transport.store(1, Relaxed);
    physical(&mut s, now, 190, None);
    assert_eq!(s.transport.load(Relaxed), 1);
    physical(&mut s, now, 360, Some(2));
    physical(&mut s, now, 420, None);
    assert_eq!(s.transport.load(Relaxed), 2);
    assert!(BUTTONS.take().is_empty());
}

#[test]
fn leaving_test_mode_with_a_held_button_cannot_dispatch() {
    let mut s = State::default();
    s.desktop.page = 1;
    s.desktop.test = true;
    s.background.unfocused = true;
    FIELD.set(Some(3));
    BUTTONS.take();
    let now = std::time::Instant::now();
    physical(&mut s, now, 0, None);
    physical(&mut s, now, 50, Some(0));
    physical(&mut s, now, 120, None);
    physical(&mut s, now, 430, None);
    assert_eq!(s.desktop.feedback, "Absenden simuliert");
    s.desktop.test = false;
    physical(&mut s, now, 500, Some(0));
    physical(&mut s, now, 560, None);
    physical(&mut s, now, 900, None);
    assert!(BUTTONS.take().is_empty());
}

#[test]
fn orange_double_toggles_without_return() {
    use std::sync::atomic::Ordering::Relaxed;
    FIELD.set(Some(7));
    BUTTONS.take();
    let mut s = State::default();
    s.background.hidden = true;
    let (tx, events) = mpsc::channel();
    s.standby = Some(UsbSession {
        events,
        cancel: Default::default(),
        ready: true,
        active: false,
    });
    let start = std::time::Instant::now();
    for base in [0, 1000] {
        physical(&mut s, start, base, None);
        for ms in [50, 190] {
            physical(&mut s, start, base + ms, Some(0));
            physical(&mut s, start, base + ms + 60, None);
        }
        physical(&mut s, start, base + 600, None);
        assert!(BUTTONS.take().is_empty());
        if base == 0 {
            assert_eq!(s.transport.load(Relaxed), 1);
            tx.send(monitor::Capture::Started(1)).unwrap();
            assert!(s.sync_grip());
        }
    }
    assert_eq!(s.transport.load(Relaxed), 2);
}

#[test]
fn gray_hold_starts_and_next_press_stops_without_pasting() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut s = State::default();
    s.desktop.last = "do not paste".into();
    let (tx, events) = mpsc::channel();
    s.standby = Some(UsbSession {
        events,
        cancel: Default::default(),
        ready: true,
        active: false,
    });
    let now = std::time::Instant::now();
    physical(&mut s, now, 0, None);
    physical(&mut s, now, 30, Some(2));
    physical(&mut s, now, 670, None);
    assert_eq!(s.transport.load(Relaxed), 1);
    tx.send(monitor::Capture::Started(1)).unwrap();
    assert!(s.sync_grip());
    physical(&mut s, now, 800, None);
    physical(&mut s, now, 900, Some(2));
    physical(&mut s, now, 990, None);
    assert_eq!(s.transport.load(Relaxed), 2);
    assert!(matches!(s.phase, Phase::Usb(..)));
    assert!(s.previous_draft.is_none());
}

fn start_take(s: &mut State) -> mpsc::Sender<monitor::Capture> {
    let (tx, events) = mpsc::channel();
    s.standby = Some(UsbSession {
        events,
        cancel: Default::default(),
        ready: true,
        active: false,
    });
    tx.send(monitor::Capture::Started(1)).unwrap();
    assert!(s.sync_grip());
    tx
}
fn hidden_take(s: &mut State) -> mpsc::Sender<monitor::Capture> {
    s.hide_window();
    let tx = start_take(s);
    assert!(s.background.in_progress());
    tx
}
fn release_grip(s: &mut State, tx: mpsc::Sender<monitor::Capture>) {
    tx.send(monitor::Capture::Finished(Ok(audio::Take {
        pcm: vec![1, 2],
        ..Default::default()
    })))
    .unwrap();
    assert!(s.poll_usb());
    assert!(matches!(s.phase, Phase::Transcribing(_)));
}

#[test]
fn standby_error_is_not_a_permanent_lockout() {
    let mut s = State {
        sensors: Some(monitor::Panel::demo()),
        ..Default::default()
    };
    let (tx, events) = mpsc::channel();
    s.standby = Some(UsbSession {
        events,
        cancel: Default::default(),
        ready: true,
        active: false,
    });
    tx.send(monitor::Capture::Finished(Err("Keine USB-Antwort")))
        .unwrap();
    assert!(s.sync_grip());
    assert!(s.standby.is_none());
    assert!(!s.sync_grip());
    s.usb_retry_at = Some(std::time::Instant::now());
    // The fixture panel has no hardware worker, so request will fail. The
    // new error shows the request ran again without a window or USB reset.
    assert!(s.sync_grip());
    assert_eq!(s.message, "USB nicht verfügbar");
    assert!(matches!(s.phase, Phase::Idle));
}

#[test]
fn interrupted_usb_reports_failure_and_preserves_draft() {
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "Earlier".into()),
        ..Default::default()
    };
    FIELD.set(Some(4));
    let tx = hidden_take(&mut s);
    tx.send(monitor::Capture::Finished(Err("USB-Stream unterbrochen")))
        .unwrap();
    assert!(s.poll_usb());
    assert!(!s.background.in_progress());
    assert_eq!(s.message, "USB-Stream unterbrochen");
    assert!(matches!(s.phase,Phase::Draft(_,ref body) if body=="Earlier"));
}

#[test]
fn visible_but_unfocused_walkie_inserts_into_the_other_app() {
    FIELD.set(Some(4));
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "Earlier".into()),
        debug: true,
        ..Default::default()
    };
    background::window_focus(&mut s, false, &mut rune::Tx::default());
    let tx = start_take(&mut s);
    release_grip(&mut s, tx);
    finish(&mut s);
    assert_eq!(INSERTIONS.take(), ["USB Test"]);
    assert!(matches!(s.phase, Phase::Draft(_,ref text) if text == "Earlier"));
}

#[test]
fn navigation_keeps_the_reader_armed_except_in_the_test_field() {
    let mut s = State::default();
    let (_tx, events) = mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    s.standby = Some(UsbSession {
        events,
        cancel: cancel.clone(),
        ready: true,
        active: false,
    });
    for tab in [5, 2, 3, 4, 0, 1] {
        s.navigate(tab);
        s.sync_grip();
        assert!(!cancel.load(std::sync::atomic::Ordering::Relaxed));
    }
    s.desktop.test = true;
    s.sync_grip();
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
}

#[test]
fn remembered_field_survives_all_tabs_without_moving_an_agent_draft() {
    FIELD.set(Some(17));
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "locked".into()),
        ..Default::default()
    };
    s.background.remember_fixture();
    for tab in [5, 1, 2, 3, 4, 0] {
        s.navigate(tab);
        let tx = start_take(&mut s);
        release_grip(&mut s, tx);
        finish(&mut s);
        assert_eq!(INSERTIONS.take(), ["USB Test"]);
        assert!(matches!(&s.phase,Phase::Draft(_,body) if body=="locked"));
    }
    s.background.local();
    s.navigate(5);
    let tx = start_take(&mut s);
    release_grip(&mut s, tx);
    finish(&mut s);
    assert!(matches!(&s.phase,Phase::Draft(_,body) if body=="locked USB Test"));
    assert!(INSERTIONS.take().is_empty());
}

#[test]
fn remembered_destination_cannot_follow_a_changed_field() {
    for change in 0..3 {
        let mut s = State::default();
        FIELD.set(Some(1));
        s.background.remember_fixture();
        if change == 0 {
            FIELD.set(None);
        }
        let tx = start_take(&mut s);
        if change == 1 {
            FIELD.set(Some(2));
        }
        release_grip(&mut s, tx);
        if change == 2 {
            FIELD.set(Some(2));
        }
        finish(&mut s);
        assert_eq!(s.background.recovery, "USB Test");
        assert!(INSERTIONS.take().is_empty());
    }
}

#[test]
fn history_replay_validates_once_and_never_retries_an_uncertain_write() {
    for (changed, uncertain) in [(true, false), (false, true), (false, false)] {
        let mut s = State {
            history: history::History::demo(),
            ..Default::default()
        };
        let text = s.history.rows[0].text.clone();
        FIELD.set(Some(7));
        s.background.remember_fixture();
        s.history_action(history::Action::Insert);
        assert!(s.background.replaying());
        if changed {
            FIELD.set(Some(9));
        }
        MISSING_RECEIPT.set(uncertain);
        for _ in 0..3 {
            background::poll(&mut s, &mut rune::Tx::default());
        }
        assert!(!s.background.replaying());
        let writes = INSERTIONS.take();
        if changed {
            assert!(writes.is_empty());
        } else {
            assert_eq!(writes, [text]);
        }
        assert_eq!(
            s.history.note == "Transkript eingefügt",
            !changed && !uncertain
        );
    }
}

#[test]
fn activation_defers_the_write_and_rechecks_before_inserting() {
    for changed in [false, true] {
        let mut s = State::default();
        FIELD.set(Some(7));
        s.background.remember_fixture();
        let tx = start_take(&mut s);
        release_grip(&mut s, tx);
        WAITING_FOR_EDITOR.set(true);
        finish(&mut s);
        assert!(INSERTIONS.take().is_empty());
        assert!(matches!(s.phase, Phase::Transcribing(_)));
        WAITING_FOR_EDITOR.set(false);
        if changed {
            FIELD.set(Some(9));
        }
        background::poll(&mut s, &mut rune::Tx::default());
        background::poll(&mut s, &mut rune::Tx::default());
        if changed {
            assert!(INSERTIONS.take().is_empty());
            assert_eq!(s.background.recovery, "USB Test");
        } else {
            assert_eq!(INSERTIONS.take(), ["USB Test"]);
        }
    }
}

#[test]
fn clicking_the_transcript_selects_local_dictation() {
    FIELD.set(Some(17));
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.state.background.remember_fixture();
    rt.frame(0.);
    rt.pointer_down(240., 510.);
    rt.pointer_up(240., 510.);
    rt.frame(0.05);
    assert!(!rt.state.background.has_external_target());
}

#[test]
fn background_grip_works_from_every_tab_and_refocusing_never_retargets() {
    FIELD.set(Some(7));
    for tab in 0..7 {
        let mut s = State::default();
        s.navigate(tab);
        background::window_focus(&mut s, false, &mut rune::Tx::default());
        let tx = start_take(&mut s);
        assert!(s.background.in_progress());
        release_grip(&mut s, tx);
        finish(&mut s);
        assert_eq!(INSERTIONS.take(), ["USB Test"]);
        assert_eq!(s.desktop.page, tab);

        let tx = start_take(&mut s);
        background::window_focus(&mut s, true, &mut rune::Tx::default());
        release_grip(&mut s, tx);
        finish(&mut s);
        assert!(INSERTIONS.take().is_empty());
        assert_eq!(s.background.recovery, "USB Test");
        assert!(matches!(s.phase, Phase::Idle));
        if tab == 0 {
            let tx = start_take(&mut s);
            assert!(!s.background.in_progress());
            background::window_focus(&mut s, false, &mut rune::Tx::default());
            release_grip(&mut s, tx);
            finish(&mut s);
            assert!(matches!(s.phase, Phase::Draft(_,ref text) if text == "USB Test"));
            assert!(INSERTIONS.take().is_empty());
        }
    }
}

#[test]
fn hidden_grip_inserts_each_take_once_without_submitting_or_touching_agent_draft() {
    FIELD.set(Some(7));
    let mut s = State {
        sessions: list().unwrap(),
        ..Default::default()
    };
    for i in 0..2 {
        if i == 1 {
            s.phase = Phase::Draft(s.sessions[1].clone(), "Earlier".into());
        }
        let tx = hidden_take(&mut s);
        release_grip(&mut s, tx);
        finish(&mut s);
        assert_eq!(s.desktop.last, "USB Test");
        assert!(s.background.recovery.is_empty() && !s.background.in_progress());
        assert!(s.pending.is_none());
        if i == 0 {
            assert!(matches!(s.phase, Phase::Idle));
        }
    }
    assert!(
        matches!(s.phase, Phase::Draft(ref t, ref body) if t.title == "Second" && body == "Earlier")
    );
    assert_eq!(INSERTIONS.take(), ["USB Test", "USB Test"]);
}

#[test]
fn uncertain_insert_never_replays_sends_or_undoes_an_older_identical_take() {
    FIELD.set(Some(7));
    let mut s = State::default();
    for uncertain in [false, true] {
        let tx = hidden_take(&mut s);
        release_grip(&mut s, tx);
        MISSING_RECEIPT.set(uncertain);
        finish(&mut s);
    }
    assert_eq!(s.message, focus::UNCONFIRMED);
    assert_eq!(s.background.recovery, "USB Test");
    assert_eq!(s.desktop.last, "USB Test");
    s.background
        .button(1, Field::button_target().ok(), &s.desktop);
    assert_eq!(INSERTIONS.take(), ["USB Test", "USB Test"]);
    assert!(BUTTONS.take().is_empty());
}

#[test]
fn hidden_take_fails_closed_at_start_release_and_completion_or_on_reopen() {
    let mut s = State {
        sessions: list().unwrap(),
        ..Default::default()
    };
    for case in 0..4 {
        FIELD.set((case != 0).then_some(1));
        let tx = hidden_take(&mut s);
        FIELD.set(Some(if case == 1 { 2 } else { 1 }));
        release_grip(&mut s, tx);
        FIELD.set(Some(if case == 2 { 2 } else { 1 }));
        if case == 3 {
            s.show_window();
        }
        finish(&mut s);
        assert!(matches!(s.phase, Phase::Idle));
        assert!(!s.message.is_empty());
        assert!(INSERTIONS.take().is_empty());
    }
    assert_eq!(
        s.background.recovery,
        "USB Test\nUSB Test\nUSB Test\nUSB Test"
    );
}

#[test]
fn release_starts_processing_on_the_first_frame_then_returns_to_ready() {
    let mut s = State {
        sensors: Some(monitor::Panel::demo()),
        ..Default::default()
    };
    s.desktop.lights.profiles[0][0] = (1, 1, 1, 1);
    s.desktop.lights.profiles[0][3] = (3, 7, 0, 1);
    let tx = start_take(&mut s);
    release_grip(&mut s, tx);
    s.update_lights(1.5);
    assert_eq!(s.sensors.as_ref().unwrap().lamp_frame(), [7, 1, 3, 0]);
    finish(&mut s);
    s.update_lights(1.6);
    assert_eq!(s.sensors.as_ref().unwrap().lamp_frame(), [1, 1, 0, 0]);
}

#[test]
fn debug_records_first_focus_failure_without_transcript() {
    FIELD.set(Some(7));
    let mut s = State {
        debug: true,
        ..Default::default()
    };
    s.background.unfocused = true;
    let tx = start_take(&mut s);
    FIELD.set(Some(8));
    background::poll(&mut s, &mut rune::Tx::default());
    FIELD.set(Some(7));
    release_grip(&mut s, tx);
    let rows = s.background.diagnostics.as_ref().unwrap();
    assert_eq!(rows[0]["stage"], "capture");
    assert_eq!(rows[1]["stage"], "focus_check");
    assert_eq!(rows[1]["error"], focus::CHANGED);
    let path = std::env::temp_dir().join(format!("walkie-routing-{}.jsonl", std::process::id()));
    let file = std::fs::File::create_new(&path).unwrap();
    s.sensors = Some(monitor::Panel::demo());
    s.complete(ResultEvent::Usb(audio::Completed {
        output: audio::Output::Transcript(Ok("USB Test".into())),
        debug_failed: false,
        led_log: Some(file),
    }));
    let data = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(!data.contains("USB Test"));
    let event: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(event["outcome"], "recovery");
    assert_eq!(event["routing"][1]["error"], focus::CHANGED);
    assert!(s.background.diagnostics.is_none());
    assert_eq!(s.background.recovery, "USB Test");
}

#[test]
fn temporary_focus_change_stays_invalid_after_switching_back() {
    FIELD.set(Some(7));
    let mut s = State::default();
    let tx = hidden_take(&mut s);
    FIELD.set(Some(8));
    background::poll(&mut s, &mut rune::Tx::default());
    FIELD.set(Some(7));
    release_grip(&mut s, tx);
    finish(&mut s);
    assert_eq!(s.message, focus::CHANGED);
    assert_eq!(s.background.recovery, "USB Test");
    assert!(INSERTIONS.take().is_empty());
}

#[test]
fn hidden_hex_error_preserves_both_drafts_and_last_transcript() {
    FIELD.set(Some(1));
    let mut s = State::default();
    s.background.recovery = "Unsent".into();
    s.desktop.last = "Previous".into();
    for result in [Ok(" ".into()), Err("Hex".into())] {
        s.phase = Phase::Draft(Target::preview(), "Earlier".into());
        let tx = hidden_take(&mut s);
        release_grip(&mut s, tx);
        s.pending = None;
        s.complete(usb_result(result));
        assert!(matches!(s.phase, Phase::Draft(_,ref body) if body == "Earlier"));
        assert_eq!(s.background.recovery, "Unsent");
        assert_eq!(s.desktop.last, "Previous");
        assert!(!s.background.in_progress() && INSERTIONS.take().is_empty());
    }
}

#[test]
fn hidden_raw_does_not_arm_and_hiding_diagnostics_keeps_the_panel() {
    let mut s = State::default();
    s.navigate(2);
    assert!(s.lab());
    s.hide_window();
    assert!(s.sensors.is_some() && !s.monitor && s.desktop.page == 0);
    s.raw = true;
    let (_tx, events) = mpsc::channel();
    s.standby = Some(UsbSession {
        events,
        cancel: Default::default(),
        ready: true,
        active: false,
    });
    assert!(s.sync_grip());
    assert!(s.standby.is_none());
}

#[test]
fn hiding_during_visible_transcription_does_not_redirect_it() {
    FIELD.set(Some(1));
    let mut s = State {
        phase: Phase::Transcribing(Target::preview()),
        ..Default::default()
    };
    s.hide_window();
    s.complete(usb_result(Ok("Only a draft".into())));
    assert!(matches!(s.phase, Phase::Draft(_,ref body) if body == "Only a draft"));
    assert!(INSERTIONS.take().is_empty());
}

#[test]
fn hidden_unplug_and_worker_failure_release_the_destination() {
    FIELD.set(Some(1));
    let mut s = State::default();
    let tx = hidden_take(&mut s);
    drop(tx);
    assert!(s.poll_usb());
    assert!(!s.background.in_progress());
    let tx = hidden_take(&mut s);
    release_grip(&mut s, tx);
    s.pending = None;
    s.complete(ResultEvent::Interrupted);
    assert!(matches!(s.phase, Phase::Idle));
    assert!(!s.background.in_progress() && INSERTIONS.take().is_empty());
}
pub(super) fn usb_result(result: Result<String, String>) -> ResultEvent {
    ResultEvent::Usb(audio::Completed {
        output: audio::Output::Transcript(result),
        led_log: None,
        debug_failed: false,
    })
}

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
fn ram_is_opt_in_replaces_one_take_and_clears_on_hide() {
    let mut s = State::default();
    let mut take = audio::Take {
        pcm: vec![0; 128],
        trim: 55,
        ..Default::default()
    };
    s.lab_audio.remember(&take);
    assert!(s.lab_audio.clip.is_none());
    s.phase = Phase::Draft(Target::preview(), "Original".into());
    s.toggle_panel(true);
    s.lab_action("p");
    s.lab_audio.remember(&take);
    assert!(
        s.lab_audio
            .clip
            .as_ref()
            .unwrap()
            .describe(Language::German)
            .contains("55 %")
    );
    take.trim = 60;
    s.lab_audio.report = Some(Report::Message("old"));
    s.lab_audio.remember(&take);
    assert!(
        s.lab_audio
            .clip
            .as_ref()
            .unwrap()
            .describe(Language::German)
            .contains("60 %")
    );
    assert!(s.lab_audio.report.is_none());
    s.lab_action("p");
    assert!(!s.lab_audio.enabled && s.lab_audio.clip.is_none());
    s.lab_action("p");
    s.lab_audio.remember(&take);
    s.hide_window();
    assert!(!s.lab_audio.enabled && s.lab_audio.clip.is_none());
    assert!(matches!(s.phase,Phase::Draft(_,ref text) if text=="Original"));
}
#[test]
fn closing_lab_drops_late_reports_without_replacing_draft() {
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "Original".into()),
        ..Default::default()
    };
    s.toggle_panel(true);
    s.lab_action("p");
    let (tx, rx) = mpsc::channel();
    s.lab_audio.pending = Some(rx);
    s.lab_action("p");
    assert!(tx.send(Report::Message("late")).is_err());
    assert!(!s.lab_audio.poll());
    s.toggle_panel(true);
    assert!(matches!(s.phase,Phase::Draft(_,ref text) if text=="Original"));
}
#[test]
fn waveform_tracks_only_the_current_take() {
    let (tx, events) = mpsc::channel();
    let mut s = State {
        standby: Some(UsbSession {
            events,
            cancel: Default::default(),
            ready: true,
            active: false,
        }),
        ..Default::default()
    };
    s.envelope.push_back(999);
    tx.send(monitor::Capture::Started(1)).unwrap();
    assert!(s.poll_standby());
    assert!(s.envelope.is_empty());
    let live = monitor::Twin {
        grip: 0.75,
        trim: Some(55),
        ..Default::default()
    };
    for level in 1..=60 {
        tx.send(monitor::Capture::Level(level, live)).unwrap();
    }
    assert!(s.poll_usb());
    assert_eq!(s.envelope.len(), 52);
    assert_eq!(s.envelope.front(), Some(&9));
    assert_eq!(s.twin(Default::default()).trim, Some(55));
    s.stop_usb();
    assert_eq!(s.twin(Default::default()).trim, None);
}
#[test]
fn unplug_during_continuation_preserves_target_and_draft() {
    for explicit in [false, true] {
        let (tx, events) = mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut s = State {
            phase: Phase::Usb(
                Target {
                    title: "Frozen".into(),
                },
                UsbSession {
                    events,
                    cancel: cancel.clone(),
                    ready: true,
                    active: true,
                },
            ),
            previous_draft: Some("Keep this".into()),
            ..Default::default()
        };
        if explicit {
            tx.send(monitor::Capture::Finished(Err("USB getrennt")))
                .unwrap();
        }
        drop(tx);
        assert!(s.poll_usb());
        assert!(
            matches!(s.phase,Phase::Draft(ref target,ref body) if target.title=="Frozen" && body=="Keep this")
        );
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(s.pending.is_none() && s.message.contains("USB"));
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
fn interrupted_workers_restore_the_draft_and_release_busy_state() {
    let poll = app().poll.unwrap();
    let mut tx = rune::Tx::default();
    for phase in [
        Phase::Loading,
        Phase::Transcribing(Target::preview()),
        Phase::Sending(Target::preview(), "Keep me".into()),
    ] {
        let loading = matches!(phase, Phase::Loading);
        let mut s = State {
            previous_draft: matches!(phase, Phase::Transcribing(_)).then(|| "Keep me".into()),
            phase,
            pending: Some(mpsc::channel().1),
            ..Default::default()
        };
        assert!(poll(&mut s, 0., &mut tx));
        assert!(s.pending.is_none() && !s.message.is_empty());
        if loading {
            assert!(matches!(s.phase, Phase::Idle));
        } else {
            assert!(matches!(&s.phase,Phase::Draft(_,text) if text=="Keep me"));
        }
    }
}
#[test]
fn debug_storage_error_does_not_hide_hex_failure() {
    let mut s = State {
        phase: Phase::Transcribing(Target::preview()),
        ..Default::default()
    };
    s.complete(ResultEvent::Usb(audio::Completed {
        output: audio::Output::Transcript(Err("Regler 49 %".into())),
        led_log: None,
        debug_failed: true,
    }));
    assert!(s.message.contains("49 %") && s.message.contains("Debug"));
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
    s.complete(usb_result(Ok(" Zwei. ".into())));
    assert!(matches!(&s.phase,Phase::Draft(t,b) if t.title=="First" && b=="Eins. Zwei."));
    for result in [Ok(" ".into()), Err("Hex".into())] {
        s.previous_draft = Some("Eins. Zwei.".into());
        s.phase = Phase::Transcribing(s.sessions[0].clone());
        s.complete(usb_result(result));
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
    s.finish_usb(audio::Output::Raw(Ok("/fixture/example.wav".into()), None));
    s.toggle_mode(true);
    assert!(s.raw && s.attachment.is_some());
    assert!(!s.sync_grip());
    s.hide_window();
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
        tx.send(monitor::Capture::Started(1)).unwrap();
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
    tx.send(monitor::Capture::Started(1)).unwrap();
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
fn hiding_during_a_visible_take_cancels_it_without_changing_its_destination() {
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
    s.hide_window();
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
        DEFAULT_SIZE,
        rune::Env {
            system_dark: true,
            scale: 1.,
        },
    );
    rt.frame(0.);
    for (x, y, expected) in [
        (390., 226., [true, false]),
        (390., 370., [true, true]),
        (150., 226., [false, true]),
        (640., 370., [false, false]),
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
fn mouse_holds_matching_mic_button_until_release() {
    for (i, y) in [214., 280., 382.].into_iter().enumerate() {
        let mut rt = rune::Runtime::new(
            State::default(),
            view,
            DEFAULT_SIZE,
            rune::Env {
                system_dark: true,
                scale: 1.,
            },
        );
        rt.frame(0.);
        rt.pointer_down(516., y);
        rt.frame(0.016);
        assert!(rt.state.pressed(["a", "s", "d"][i]));
        assert!(rt.state.twin(Default::default()).buttons[i]);
        rt.pointer_up(516., y);
        rt.frame(0.016);
        assert_eq!(rt.state.twin(Default::default()).buttons, [false; 3]);
    }
}
#[test]
fn test_field_recognises_gestures_without_delivery() {
    let mut s = State::default();
    s.navigate(1);
    s.desktop.test = true;
    let start = std::time::Instant::now();
    let mut step = |ms, down, grip| {
        let t = monitor::Twin {
            buttons: [down, false, false],
            grip,
            ..Default::default()
        };
        s.desktop
            .test_buttons(Some(t), start + std::time::Duration::from_millis(ms));
        s.desktop.feedback.clone()
    };
    step(0, true, 0.);
    step(32, false, 0.);
    assert_eq!(step(330, false, 0.), "Absenden simuliert");
    step(400, true, 0.);
    step(440, false, 0.);
    step(510, true, 0.);
    assert!(step(560, false, 0.).starts_with("Doppelt"));
    step(600, true, 0.);
    assert!(step(1200, false, 0.).starts_with("Halten"));
    step(1400, true, 1.);
    assert!(step(1450, false, 1.).starts_with("Beim Diktieren"));
    assert!(matches!(s.phase, Phase::Idle) && s.pending.is_none());
}

#[test]
fn navigation_preserves_draft_and_modes() {
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "bewahren".into()),
        ..Default::default()
    };
    for tab in [1, 2, 3, 4, 0] {
        s.navigate(tab);
        assert_eq!(s.desktop.page, tab);
        assert_eq!(s.monitor, matches!(tab, 2 | 3));
        s.toggle_mode(true);
        assert!(!s.raw);
        assert!(matches!(&s.phase,Phase::Draft(_,t) if t=="bewahren"));
    }
}

#[test]
fn header_menus_share_the_row_above_the_tabs() {
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    let mut click = |x, y| {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..15 {
            rt.frame(0.05);
        }
        (
            rt.state.desktop.menu,
            rt.state.desktop.page,
            rt.state.desktop.profile,
        )
    };
    assert_eq!(click(535., 28.), (1, 0, 0));
    assert_eq!(click(648., 28.), (2, 0, 0));
    assert_eq!(click(230., 78.), (0, 0, 1));
    assert_eq!(click(648., 28.), (2, 0, 1));
    assert_eq!(click(535., 28.), (1, 0, 1));
    assert_eq!(click(535., 28.), (0, 0, 1));
    assert_eq!(click(648., 28.), (2, 0, 1));
    assert_eq!(click(180., 115.), (0, 1, 1));
    assert_eq!(click(75., 78.), (0, 0, 1));
}

#[test]
fn led_preview_edits_only_the_active_profile_and_event() {
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.state.navigate(5);
    rt.frame(0.);
    for (x, y) in [
        (100., 358.),
        (440., 203.),
        (450., 322.),
        (685., 402.),
        (690., 457.),
    ] {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
    }
    let profiles = rt.state.desktop.lights.profiles;
    assert_eq!(profiles[0][1], (3, 18, 2, 4));
    assert_eq!(profiles[0][2], lights::STANDARD[2]);
    assert_eq!(profiles[1], lights::STANDARD);
    assert!(matches!(rt.state.phase, Phase::Idle));
}

#[test]
fn live_lab_keeps_the_shared_display_dark_and_fades_in_gradually() {
    let mut rt = rune::Runtime::new(
        State {
            sensors: Some(monitor::Panel::demo()),
            ..Default::default()
        },
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    for (from, to) in [(0, 2), (2, 0), (0, 2), (2, 4), (4, 2)] {
        let x = DEFAULT_SIZE.0 * ([0, 1, 3, 4, 6, 2, 5][to] as f32 + 0.5) / 7.;
        rt.pointer_down(x, 80.);
        rt.pointer_up(x, 80.);
        let mut previous = 0.;
        for frame in 0..30 {
            rt.frame(1. / 60.);
            let elements = rt.elements();
            let opacity = |key| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .opacity
            };
            if from != 4 && to != 4 {
                assert!(opacity("display-backing") > 0.99);
            }
            if to == 2 {
                let current = opacity("monitor");
                if frame < 8 {
                    assert!(opacity("lab-tools") < 0.01 && opacity("audio-content") < 0.01);
                }
                if frame == 29 {
                    assert!(opacity("lab-tools") > 0.99 && opacity("audio-content") > 0.99);
                }
                assert!(
                    (previous..=previous + 0.10).contains(&current),
                    "{from} → {to}: {previous} to {current}"
                );
                previous = current;
            }
        }
        assert_eq!(rt.state.desktop.page, to);
        if to == 2 {
            assert!(previous > 0.99);
        }
    }
}

#[test]
fn all_tab_directions_animate_and_allow_reversal() {
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    // Visit each directed pair once, then reverse twice before settling.
    for (i, tab) in [
        1, 2, 3, 4, 0, 2, 4, 1, 3, 0, 3, 1, 4, 2, 0, 4, 3, 2, 1, 0, 5, 1, 5, 2, 5, 3, 5, 4, 5, 0,
        6, 1, 6, 2, 6, 3, 6, 4, 6, 5, 6, 0, 1, 0, 1,
    ]
    .into_iter()
    .enumerate()
    {
        let x = DEFAULT_SIZE.0 * ([0, 1, 3, 4, 6, 2, 5][tab] as f32 + 0.5) / 7.;
        rt.pointer_down(x, 80.);
        rt.pointer_up(x, 80.);
        rt.frame(0.016);
        assert_eq!(rt.state.desktop.page, tab);
        assert!(rt.animating(), "missing transition to tab {tab}");
        for _ in 0..if i < 30 { 12 } else { 2 } {
            rt.frame(0.05);
        }
    }
    for _ in 0..24 {
        rt.frame(0.05);
    }
    assert!(!rt.animating());
    assert_eq!(rt.state.desktop.page, 1);
}

#[test]
fn mic_icon_starts_and_releases_hex() {
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    rt.pointer_down(245., 224.);
    rt.frame(0.016);
    assert!(matches!(rt.state.phase, Phase::Recording(..)));
    rt.pointer_up(245., 224.);
    rt.frame(0.016);
    assert!(matches!(rt.state.phase, Phase::Transcribing(..)));
}

#[test]
fn language_switch_preserves_the_draft_profile_and_lab_text() {
    let mut s = State {
        phase: Phase::Draft(Target::preview(), "Aufnahme".into()),
        ..Default::default()
    };
    s.navigate(1);
    s.profile(2);
    s.assign(0, 9);
    s.navigate(4);
    let mut rt = rune::Runtime::new(
        s,
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    assert_eq!(rt.state.desktop.language, Language::German);
    for (x, expected) in [(697., Language::English), (610., Language::German)] {
        rt.pointer_down(x, 188.);
        rt.pointer_up(x, 188.);
        for _ in 0..15 {
            rt.frame(0.05);
        }
        assert_eq!(rt.state.desktop.language, expected);
        assert_eq!(rt.state.desktop.profile, 2);
        assert_eq!(rt.state.desktop.keys(), [9, 5, 2]);
        assert!(matches!(&rt.state.phase, Phase::Draft(_, body) if body == "Aufnahme"));
    }
    let report = Report::Comparison {
        original: Ok("Keine Sprache erkannt".into()),
        adjusted: Err("Keine Sprache erkannt"),
        mode: "Manuell",
        boost: 3.,
    };
    assert_eq!(
        report.render(Language::English),
        "A · Original\nKeine Sprache erkannt\n\nB · Manual +3.0 dB\nNo speech detected"
    );
    assert_eq!(
        Language::English.message("Keine Sprache erkannt · Regler 55 %\nVersuch 70 %."),
        "No speech detected · Dial 55 %\nTry 70%."
    );
}

#[test]
fn canceled_drag_clears_feedback_and_clicks_still_assign() {
    let mut s = State::default();
    s.navigate(1);
    s.set_language(Language::English);
    let mut rt = rune::Runtime::new(
        s,
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    rt.pointer_down(710., 240.);
    for x in [680., 520., 389.] {
        rt.pointer_move(x, 248.);
        rt.frame(0.016);
    }
    assert_eq!(rt.state.desktop.dragging, Some(3));
    assert_eq!(rt.state.desktop.drop_target, Some(0));
    rt.pointer_move(200., 340.);
    rt.frame(0.016);
    assert_eq!(rt.state.desktop.drop_target, None);
    rt.pointer_up(200., 340.);
    rt.frame(0.016);
    assert_eq!(rt.state.desktop.dragging, None);
    assert_eq!(rt.state.desktop.selected, None);
    assert_eq!(rt.state.desktop.keys(), [0, 1, 2]);
    rt.pointer_down(710., 240.);
    rt.pointer_up(710., 240.);
    rt.frame(0.016);
    assert_eq!(rt.state.desktop.selected, Some(3));
    rt.pointer_down(390., 300.);
    rt.pointer_up(390., 300.);
    rt.frame(0.016);
    assert_eq!(rt.state.desktop.keys(), [0, 3, 2]);
    assert_eq!(rt.state.desktop.selected, None);
}

#[test]
fn drag_to_bind_in_one_profile_and_restore() {
    let mut rt = rune::Runtime::new(
        State::default(),
        view,
        DEFAULT_SIZE,
        rune::Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    rt.pointer_down(165., 80.);
    rt.pointer_up(165., 80.);
    for _ in 0..40 {
        rt.frame(0.016);
    }
    assert_eq!(rt.state.desktop.page, 1);
    rt.pointer_down(707., 235.);
    for x in (317..707).rev().step_by(10) {
        rt.pointer_move(x as f32, 243.);
        rt.frame(0.016);
    }
    rt.pointer_up(317., 243.);
    rt.frame(0.016);
    assert_eq!(rt.state.desktop.dragging, None);
    assert_eq!(rt.state.desktop.drop_target, None);
    assert_eq!(rt.state.desktop.keys(), [3, 1, 2]);
    rt.state.profile(1);
    rt.state.assign(1, 9);
    rt.state.profile(0);
    assert_eq!(rt.state.desktop.keys(), [3, 1, 2]);
    rt.state.restore_controls(true);
    assert_eq!(rt.state.desktop.keys(), [0, 1, 2]);
    rt.state.restore_controls(false);
    assert_eq!(rt.state.desktop.keys(), [3, 1, 2]);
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
