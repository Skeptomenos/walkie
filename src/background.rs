use super::{Key, KeyEvent, Language, Phase, State, label, rgb};
use rune::{
    App, Cx, DisplayTarget, El, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions,
    OverlaySpec, ScreenEdge, ShortcutPhase, row,
};

const SHORTCUT: &str = "ctrl+alt+shift+r";

#[derive(Default)]
pub(super) struct Background {
    indicator: Option<OverlayHandle<Language>>,
    pub(super) active: bool,
}

fn indicator(lang: &Language, _: &mut Cx<Language>) -> El {
    row()
        .size(180., 40.)
        .radius(20.)
        .fill(rgb(0x231f1e))
        .center()
        .gap(9.)
        .child(row().size(10., 10.).radius(5.).fill(rgb(0xff5634)))
        .child(label(
            lang.text("Walkie · Aufnahme"),
            14.,
            600.,
            rgb(0xfff8ef),
        ))
}

pub(super) fn install(mut app: App<State>) -> App<State> {
    let hud = app.overlay(
        OverlaySpec::new("Walkie", (180., 40.), indicator)
            .edge(ScreenEdge::Bottom)
            .margin(36.)
            .options(OverlayOptions {
                display: DisplayTarget::UnderPointer,
                keys: KeyPolicy::None,
                input: OverlayInput::None,
                ..Default::default()
            }),
        Language::default(),
    );
    app.handle()
        .update(move |s, _| s.background.indicator = Some(hud));
    app.global_shortcut_hold(SHORTCUT, |s, event, tx| {
        shortcut(s, event.phase);
        tx.instant();
    })
}

fn shortcut(s: &mut State, phase: ShortcutPhase) {
    match phase {
        ShortcutPhase::Pressed
            if !s.monitor && !s.background.active && matches!(s.phase, Phase::Idle) =>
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
                if let Some(hud) = &s.background.indicator {
                    let lang = s.desktop.language;
                    hud.update(move |language, _| *language = lang);
                    hud.show();
                }
            }
        }
        ShortcutPhase::Released if s.background.active => {
            s.release();
            poll(s);
        }
        _ => {}
    }
}

// Also clear the indicator when another stop path ends the recording.
pub(super) fn poll(s: &mut State) {
    if s.background.active && !matches!(s.phase, Phase::Recording(..)) {
        s.background.active = false;
        if let Some(hud) = &s.background.indicator {
            hud.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ShortcutPhase::{Pressed, Released};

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
