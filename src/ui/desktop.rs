use super::*;
use controls::{ACTIONS, GESTURES, PROFILES};
pub(super) fn control_center(s: &State, width: f32) -> El {
    let d = &s.desktop;
    let lang = d.language;
    let mut gestures = row().key("gestures").w_full().gap(1.).fill(rgb(0xbcbeba));
    for (i, name) in GESTURES.iter().enumerate() {
        gestures = gestures.child(
            button(lang.text(name), d.gesture == i, move |s| {
                s.desktop.gesture = i;
                s.desktop.selected = None
            })
            .key(format!("gesture-{i}"))
            .grow(1.),
        );
    }
    // Reserve room on both sides for the fixed grip and the three bindings.
    let scale = ((width - 238.) / 260.).clamp(1.45, 1.85);
    let mut board = col().grow(1.).min_h(0.).child(gestures).child(
        row()
            .w_full()
            .grow(1.)
            .center()
            .child(microphone(s, twin(s), accent(), [false, false]).scale(scale))
            .child(col().w(63. * scale)),
    );
    if d.test {
        board = board.child(
            row()
                .w_full()
                .items_center()
                .padding(12.)
                .fill(ink())
                .child(label(
                    if d.feedback.is_empty() {
                        lang.text("Test · Taste drücken")
                    } else {
                        &d.feedback
                    },
                    14.,
                    500.,
                    Color::WHITE,
                ))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .h(30.)
                        .scroll(ScrollSpec { stick_bottom: true })
                        .child(
                            label(
                                &d.sample,
                                13.,
                                500.,
                                if d.highlighted { ink() } else { Color::WHITE },
                            )
                            .w_full()
                            .wrap()
                            .fill(if d.highlighted {
                                accent()
                            } else {
                                ink()
                            }),
                        ),
                )
                .child(button(lang.text("Leeren"), true, |s| s.desktop.clear_test()).w(58.)),
        )
    }
    board = board.child(line()).child(
        row()
            .w_full()
            .items_center()
            .padding(8.)
            .child(label(
                lang.text(d.dragging.or(d.selected).map_or("Belegung", |i| ACTIONS[i])),
                13.,
                550.,
                ink(),
            ))
            .child(space())
            .child(
                button(lang.text("Rückgängig"), false, |s| {
                    s.restore_controls(false)
                })
                .w(85.),
            )
            .child(
                button(lang.text("Zurücksetzen"), false, |s| {
                    s.restore_controls(true)
                })
                .w(100.),
            ),
    );
    let mut library = col().w(213.).gap(1.).fill(ink()).child(
        row()
            .w_full()
            .center()
            .gap(6.)
            .h(33.)
            .fill(if d.dragging.is_some() {
                accent()
            } else {
                paper()
            })
            .child(rune::icon(symbol!("assign-left", "M21 12H3 M9 6L3 12L9 18"), 17.).color(ink()))
            .child(label(
                lang.text(if d.dragging.is_some() {
                    "Auf Taste ablegen"
                } else if d.selected.is_some() {
                    "Taste anklicken"
                } else {
                    "Aktion auf Taste ziehen"
                }),
                13.,
                550.,
                ink(),
            )),
    );
    for j in 0..ACTIONS.len().div_ceil(2) {
        let mut r = row().gap(1.).w_full().grow(1.);
        for i in [2 * j, 2 * j + 1] {
            if i >= ACTIONS.len() {
                break;
            }
            let name = lang.text(ACTIONS[i]);
            let selected = d.dragging.or(d.selected) == Some(i);
            let item = col()
                .key(format!("action-{i}"))
                .w(106.)
                .grow(1.)
                .center()
                .gap(2.)
                .role("button")
                .label(name)
                .cursor(rune::Cursor::Grab)
                .fill(if selected { accent() } else { rgb(0xfafaf8) })
                .drag_payload(i)
                .on_payload_drag_start(move |s: &mut State, _, tx| {
                    s.desktop.selected = None;
                    s.desktop.dragging = Some(i);
                    tx.instant();
                })
                .on_payload_drag_end(|s: &mut State, _, tx| {
                    s.desktop.end_drag();
                    tx.instant();
                })
                .hover_fill(if selected { accent() } else { rgb(0xe4e5e2) })
                .drag_preview_label(name)
                .on_press(move |s: &mut State| {
                    s.desktop.selected = if s.desktop.selected == Some(i) {
                        None
                    } else {
                        Some(i)
                    }
                })
                .child(
                    rune::icon(
                        symbol!(
                            "drag-grip",
                            "M8 5h.5 M15 5h.5 M8 12h.5 M15 12h.5 M8 19h.5 M15 19h.5"
                        ),
                        17.,
                    )
                    .color(rgb(0x72746f))
                    .absolute(3., 4.),
                )
                .child(rune::icon(action_icon(i), 20.).color(ink()))
                .child(label(name, 11.5, 500., ink()));
            r = r.child(item)
        }
        library = library.child(r)
    }
    row()
        .grow(1.)
        .w_full()
        .child(board)
        .child(col().w(1.).fill(ink()))
        .child(library)
}

pub(super) fn lab_tools(s: &State) -> El {
    let l = &s.lab_audio;
    let lang = s.desktop.language;
    let mut tools = row().items_center().w_full().gap(5.);
    for (i, name) in ["Live", "Letzte Aufnahme", "Testsignal"]
        .into_iter()
        .enumerate()
    {
        tools = tools.child(
            button(
                lang.text(name),
                if i == 0 {
                    !l.playback_view
                } else {
                    l.playback_view && s.desktop.signal == (i == 2)
                },
                move |s| {
                    s.desktop.signal = i == 2;
                    s.lab_audio.playback_view = i != 0;
                },
            )
            .w([52., 128., 89.][i]),
        );
    }
    tools
        .child(space())
        .child(button("Debug", s.debug, |s| s.toggle_mode(false)).w(62.))
        .child(
            button(
                lang.text(if l.enabled { "RAM an" } else { "RAM aus" }),
                l.enabled,
                |s| s.lab_action("p"),
            )
            .w(75.),
        )
}

pub(super) fn lab_clip(s: &State) -> El {
    let l = &s.lab_audio;
    let lang = s.desktop.language;
    let mut sheet = col().w_full().grow(1.).gap(9.);
    let peaks = if s.desktop.signal {
        (0..96)
            .map(|i| {
                let t = i as f32;
                0.3981 * (t * 0.19).cos().powi(4) * (t * 1.6).cos().abs()
            })
            .collect()
    } else if let Some(clip) = &l.clip {
        if let Some(report) = &l.report {
            return sheet
                .child(
                    col()
                        .w_full()
                        .grow(1.)
                        .min_h(0.)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .padding(12.)
                        .fill(ink())
                        .child(
                            label(&report.render(lang), 15., 400., Color::WHITE)
                                .w_full()
                                .wrap(),
                        ),
                )
                .child(button(lang.text("Zurück"), false, |s| s.lab_action("esc")));
        }
        sheet = sheet.child(label(&clip.describe(lang), 13., 550., ink()));
        clip.peaks()
    } else {
        return sheet.child(
            col()
                .w_full()
                .grow(1.)
                .center()
                .gap(14.)
                .child(label(
                    lang.text(if s.raw {
                        "RAW deaktivieren, um ein Diktat zu puffern."
                    } else if l.enabled {
                        "Ein Diktat mit dem USB-Griff aufnehmen."
                    } else {
                        "Der Puffer ist ausgeschaltet."
                    }),
                    15.,
                    500.,
                    ink(),
                ))
                .child(
                    button(
                        lang.text(if s.raw {
                            "Textmodus"
                        } else if l.enabled {
                            "Zum Mikrofon"
                        } else {
                            "Puffer aktivieren"
                        }),
                        true,
                        |s| {
                            if s.raw {
                                s.toggle_mode(true)
                            } else if s.lab_audio.enabled {
                                s.navigate(0)
                            } else {
                                s.lab_action("p")
                            }
                        },
                    )
                    .w(154.),
                ),
        );
    };
    let factor = 10f32.powf(l.gain.unwrap_or(0) as f32 / 20.);
    let peak = peaks.iter().copied().fold(0., f32::max) * factor;
    let mut plot = row()
        .w_full()
        .items_center()
        .padding(12.)
        .gap(2.)
        .fill(ink())
        .h(132.);
    for value in peaks {
        let v = value * factor;
        plot = plot.child(
            col()
                .w(1.)
                .grow(1.)
                .h((104. * v).clamp(2., 104.))
                .fill(if v > 1. { rgb(0xff3030) } else { accent() }),
        )
    }
    let level = if peak > 1. {
        format!(
            "{} · +{:.1} dB",
            lang.text("Übersteuert"),
            20. * peak.log10()
        )
    } else if peak == 0. {
        lang.text("Stille").into()
    } else {
        format!("Peak {:.1} dBFS", 20. * peak.log10())
    };
    sheet = sheet
        .child(plot)
        .child(
            row()
                .items_center()
                .w_full()
                .child(label(
                    &level,
                    15.,
                    550.,
                    if peak > 1. { rgb(0xb23406) } else { ink() },
                ))
                .child(space())
                .child(label(
                    if s.desktop.signal {
                        "Simulation"
                    } else {
                        lang.text("Original bleibt unverändert")
                    },
                    13.,
                    450.,
                    ink(),
                )),
        )
        .child(line());
    let mut gain =
        row()
            .items_center()
            .gap(2.)
            .w_full()
            .child(label("Gain · dB  ", 13., 550., ink()));
    for db in 0..=12 {
        gain = gain.child(
            button(&db.to_string(), l.gain == Some(db), move |s| {
                s.lab_audio.gain = Some(db)
            })
            .grow(1.),
        )
    }
    sheet = sheet.child(gain);
    if !s.desktop.signal {
        sheet = sheet.child(
            row()
                .items_center()
                .gap(8.)
                .child(
                    button(lang.text("Adaptiv"), l.gain.is_none(), |s| {
                        s.lab_audio.gain = None
                    })
                    .w(94.),
                )
                .child(button("Hex A / B", true, |s| s.lab_action("v")).w(103.))
                .child(button(lang.text("WAV sichern"), false, |s| s.lab_action("w")).w(105.)),
        );
    }
    sheet
}
pub(super) fn ink() -> Color {
    rgb(0x1d1e1b)
}
pub(super) fn paper() -> Color {
    rgb(0xf0f1ef)
}
fn accent() -> Color {
    rgb(0xff6020)
}
fn line() -> El {
    col().w_full().h(1.).fill(rgb(0xbcbeba))
}
fn space() -> El {
    col().grow(1.)
}
const MARK: &rune::Icon = symbol!(
    "walkie-wave",
    "M1 11V13 M5 7V17 M9 3V21 M13 5V19 M17 8V16 M21 10V14"
);
pub(super) fn action_icon(i: usize) -> &'static rune::Icon {
    match i {
        0 => symbol!("return", "M20 5V15H4 M10 9L4 15L10 21"),
        1 => symbol!("undo", "M9 5L3 11L9 17 M3 11H13Q21 11 21 20"),
        2 => symbol!("paste", "M8 5H5V21H19V5H16 M8 3H16V7H8Z M9 12H15 M9 16H13"),
        3 => symbol!("para", "M14 4V20 M18 4V20 M21 4H9A5 5 0 0 0 9 14H14"),
        4 => symbol!("tab", "M3 12H16 M11 7L16 12L11 17 M21 4V20"),
        5 => symbol!("esc", "M6 6L18 18 M6 18L18 6"),
        6 => symbol!(
            "select",
            "M7 3H3V7 M17 3H21V7 M3 17V21H7 M17 21H21V17 M7 8H17V16H7Z"
        ),
        7 => symbol!("blank", "M3 10V16H21V10"),
        8 => symbol!("copy", "M9 9H20V21H9Z M5 15H3V3H14V5"),
        9 => symbol!("next", "M4 5L14 12L4 19Z M18 5V19"),
        10 => symbol!("prev", "M20 5L10 12L20 19Z M6 5V19"),
        12 => symbol!(
            "continuous",
            "M12 12C8 3 2 6 2 12S8 21 12 12S22 3 22 12S16 21 12 12"
        ),
        _ => symbol!("empty", "M5 12H19"),
    }
}
fn button(name: &str, active: bool, click: impl Fn(&mut State) + 'static) -> El {
    col()
        .h(33.)
        .center()
        .role("button")
        .label(name.to_owned())
        .cursor(rune::Cursor::Pointer)
        .fill(if active { ink() } else { paper() })
        .on_press(move |s: &mut State| click(s))
        .child(label(
            name,
            13.,
            500.,
            if active { Color::WHITE } else { ink() },
        ))
}
pub(super) fn header(s: &State, width: f32) -> El {
    let d = &s.desktop;
    let mut bar = row().w_full().items_center().padding(12.).gap(6.).child(
        row()
            .key("window-title")
            .items_center()
            .gap(6.)
            .hit()
            .window_drag()
            .grow(1.)
            .child(rune::icon(MARK, 28.).color(ink()))
            .child(label("walkie", 30., 600., ink())),
    );
    if d.page == 1 {
        bar = bar.child(page_transition(
            button(
                if width < 700. {
                    "Test"
                } else {
                    d.language.text("Testfeld")
                },
                d.test,
                |s| {
                    s.desktop.clear_test();
                    s.desktop.test = !s.desktop.test
                },
            )
            .w(52.),
            "test-toggle",
        ));
    }
    for (i, title) in [
        if s.raw {
            "Modus · RAW"
        } else {
            "Modus · Text"
        },
        PROFILES[d.profile],
    ]
    .into_iter()
    .enumerate()
    {
        let id = i + 1;
        bar = bar.child(
            col()
                .key(if i == 0 {
                    "mode-selector"
                } else {
                    "profile-selector"
                })
                .w(if i == 0 { 118. } else { 104. })
                .gap(1.)
                .child(
                    button(
                        &format!("{}  ⌄", d.language.text(title)),
                        d.menu == id,
                        move |s| {
                            s.battery_menu = false;
                            s.desktop.menu = if s.desktop.menu == id { 0 } else { id }
                        },
                    )
                    .key(if i == 0 {
                        "toggle-mode"
                    } else {
                        "toggle-profile"
                    })
                    .w_full(),
                )
                .child(
                    col()
                        .h(1.)
                        .w_full()
                        .fill(if i == 0 && s.raw { accent() } else { ink() }),
                ),
        );
        if i == 0 && s.debug {
            bar = bar.child(
                button("DBG", false, |s| s.toggle_mode(false))
                    .key("debug-toggle")
                    .w(40.)
                    .fill(accent()),
            )
        }
    }
    bar.child(
        col()
            .size(30., 32.)
            .center()
            .key("close")
            .role("button")
            .label(d.language.text("Ausblenden"))
            .cursor(rune::Cursor::Pointer)
            .help(d.language.text("Hintergrunddiktat"))
            .on_press(|_: &mut State, tx: &mut rune::Tx| tx.close_window())
            .child(label("−", 19., 500., ink())),
    )
}
const MENU_HEIGHT: f32 = 33.;
const MENU_MOTION: rune::Spring = rune::Spring::new(0.34, 0.);

pub(super) fn tabs(s: &State) -> El {
    let mut tabs = row().w_full().gap(1.).fill(ink());
    for (i, name) in [
        (0, "Mikrofon"),
        (1, "Control Center"),
        (5, "LEDs"),
        (2, "Audio-Labor"),
        (3, "Sensoren"),
        (6, "Verlauf"),
        (4, "Einstellungen"),
    ] {
        tabs = tabs.child(
            button(s.desktop.language.text(name), i == s.desktop.page, |_| {})
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.navigate(i);
                    tx.animated();
                })
                .key(format!("tab-{i}"))
                .w(1.)
                .grow(1.)
                .h(39.),
        );
    }
    col()
        .key("tab-bar")
        .motion(MENU_MOTION)
        .w_full()
        .fill(ink())
        .child(col().h(1.))
        .child(tabs)
        .child(col().h(1.))
}
mod history;
pub(super) use history::history_page;

pub(super) fn menu(s: &State) -> El {
    use rune::{AnimExt, Curve, Easing, Transition};
    // Keep the tab bar on one track, even when switching directly between menus.
    let drawer = col()
        .key("header-drawer")
        .w_full()
        .clip_y()
        .motion(MENU_MOTION);
    let mut menu = row().w_full().h(MENU_HEIGHT).gap(1.).fill(rgb(0xbcbeba));
    match s.desktop.menu {
        1 => {
            for (i, name) in ["Text · Hex", "RAW · WAV", "Debug"].iter().enumerate() {
                menu = menu.child(
                    button(name, [!s.raw, s.raw, s.debug][i], move |s| {
                        if i == 2 || s.raw != (i == 1) {
                            s.toggle_mode(i != 2)
                        }
                        s.desktop.menu = 0
                    })
                    .grow(1.)
                    .help(s.desktop.language.text(if i == 2 {
                        "Audio und Diagnosedaten lokal speichern"
                    } else if i == 1 {
                        "USB-Audio lokal speichern, ohne Hex"
                    } else {
                        "Lokal transkribieren"
                    })),
                )
            }
        }
        2 => {
            for (i, name) in PROFILES.iter().enumerate() {
                menu = menu.child(
                    button(
                        s.desktop.language.text(name),
                        s.desktop.profile == i,
                        move |s| s.profile(i),
                    )
                    .grow(1.),
                )
            }
        }
        _ => return drawer.h(0.),
    }
    let key = if s.desktop.menu == 1 {
        "mode-options"
    } else {
        "profile-options"
    };
    // The two lists have different column widths. Clear the first set of
    // labels before revealing the next one in the same space.
    drawer.h(MENU_HEIGHT).child(
        menu.key(key)
            .transition(Transition::opacity())
            .transition_motion(
                Curve::tween(0.14, Easing::EASE_OUT).delay(0.12),
                Curve::tween(0.08, Easing::EASE_OUT),
            ),
    )
}
fn twin(s: &State) -> monitor::Twin {
    s.twin(
        s.sensors
            .as_ref()
            .and_then(monitor::Panel::twin)
            .unwrap_or_default(),
    )
}
pub(super) fn home(s: &State, status: &str, draft: &str, w: f32, h: f32, recording: bool) -> El {
    let lang = s.desktop.language;
    let mut stage = col().grow(1.).w_full().min_h(0.).padding(14.);
    let critical = s.sensors.as_ref().is_some_and(|p| p.battery.critical);
    let mut info = row()
        .w_full()
        .child(label("EP–2350    FX–MIC", 13., 500., rgb(0x50514e)))
        .child(space());
    if critical {
        info = info
            .child(label(
                lang.text("Batterien prüfen"),
                13.,
                600.,
                rgb(0xb1390b),
            ))
            .child(col().w(8.))
    }
    info = info.child(
        col()
            .items_center()
            .gap(3.)
            .child(label(
                if status.is_empty() {
                    "USB …"
                } else {
                    lang.text(status)
                },
                13.,
                550.,
                if recording { rgb(0xb1390b) } else { ink() },
            ))
            .child(battery_control(s, ink())),
    );
    // Keep the twin in the same sibling slot throughout the disclosure.
    let motion = rune::Spring::new(if s.battery_menu { 0.38 } else { 0.48 }, 0.);
    let mut drawer = col().key("battery-drawer").w_full().h(0.).motion(motion);
    if s.battery_menu {
        drawer = drawer.h(36.).center().child(battery_options(s, ink()));
    }
    stage = stage.child(info).child(drawer);
    let recover = !s.background.recovery.is_empty() && !recording;
    let extra = if s.desktop.menu != 0 { MENU_HEIGHT } else { 0. } + if recover { 64. } else { 0. };
    let mut scale = ((w - 36.) / 329.)
        .min((h - 272. - extra) / 121.)
        .clamp(1., 2.8);
    if s.battery_menu {
        scale -= 36. / 121.;
    }
    stage = stage.child(
        col()
            .key("twin-stage")
            .motion(motion)
            .center()
            .grow(1.)
            .w_full()
            .child(
                microphone(s, twin(s), accent(), s.covers_off)
                    .key("desktop-twin")
                    .scale(scale)
                    .motion(motion),
            ),
    );
    let mut strip = col()
        .key("display")
        .w_full()
        .h(TRANSCRIPT_HEIGHT)
        .padding(12.)
        .gap(6.)
        .fill(rgb(0x222320));
    let destination = s
        .sessions
        .get(s.index)
        .map(|t| format!("{} · {}", t.project_label(), t.title));
    let mut head = row()
        .items_center()
        .w_full()
        .gap(7.)
        .child(
            label(
                if s.raw {
                    "RAW · WAV"
                } else if s.background.has_external_target() && !recording {
                    lang.text("In Walkie diktieren")
                } else if draft.is_empty() {
                    lang.text("Letztes Transkript")
                } else {
                    lang.text("Entwurf")
                },
                12.,
                500.,
                rgb(0xc3c6bc),
            )
            .role("button")
            .cursor(rune::Cursor::Pointer)
            .on_press(|s: &mut State| s.select_local_draft()),
        )
        .child(space());
    if let Some(title) = destination.as_ref().filter(|_| !recording) {
        let short = if title.chars().count() > 26 {
            format!("{}…", title.chars().take(25).collect::<String>())
        } else {
            title.clone()
        };
        head = head.child(label(&short, 12., 550., Color::WHITE).help(title.clone()));
    }
    if recording {
        if matches!(s.phase, Phase::Usb(..))
            && s.transport.load(std::sync::atomic::Ordering::Relaxed) == 1
        {
            head = head.child(
                button(lang.text("Stopp"), true, |s| s.toggle_continuous())
                    .key("stop-continuous")
                    .w(74.)
                    .fill(accent()),
            );
        }
        head = head.child(waveform(s, accent()).w(215.))
    } else if matches!(s.phase, Phase::Draft(..)) {
        if !s.raw {
            head = head.child(button(lang.text("Kopieren"), true, |_| {}).w(76.).on_press(
                |s: &mut State, tx: &mut rune::Tx| {
                    if let Phase::Draft(_, body) = &s.phase {
                        tx.copy(body.clone())
                    }
                },
            ))
        }
        head = head.child(button(lang.text("Verwerfen"), true, |s| s.tap("esc")).w(82.));
        if let Some(t) = s.sessions.get(s.index) {
            head = head.child(
                button(lang.text("Senden"), false, |s| s.tap("d"))
                    .w(72.)
                    .fill(accent())
                    .help(t.title.clone()),
            )
        }
    } else if !s.sessions.is_empty() {
        head = head.child(button(lang.text("Ziel wählen"), true, |s| s.tap("s")).w(99.))
    } else if !s.envelope.is_empty() {
        head = head.child(waveform(s, accent()).w(215.))
    }
    let text = if !draft.is_empty() {
        draft
    } else if s.raw {
        lang.text("USB-Griff halten")
    } else if s.desktop.last.is_empty() {
        lang.text("Griff zum Diktieren halten")
    } else {
        &s.desktop.last
    };
    strip = strip.child(head).child(
        col()
            .key("dictation-target")
            .role("button")
            .label(lang.text("In Walkie diktieren"))
            .cursor(rune::Cursor::Pointer)
            .on_press(|s: &mut State| s.select_local_draft())
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec { stick_bottom: true })
            .child(if s.desktop.select_draft && !draft.is_empty() {
                label(text, 16., 400., ink()).w_full().wrap().fill(accent())
            } else {
                label(text, 16., 400., Color::WHITE).w_full().wrap()
            }),
    );
    if !s.message.is_empty() {
        stage = stage.child(
            label(&lang.message(&s.message), 12., 550., rgb(0x943505))
                .w_full()
                .wrap(),
        )
    }
    if recover {
        stage = stage.child(
            row()
                .key("unsent-dictation")
                .items_center()
                .w_full()
                .gap(6.)
                .child(label(lang.text("Hintergrundentwurf"), 13., 550., ink()))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .h(48.)
                        .scroll(ScrollSpec { stick_bottom: true })
                        .child(
                            label(&s.background.recovery, 14., 400., ink())
                                .w_full()
                                .wrap(),
                        ),
                )
                .child(button(lang.text("Kopieren"), true, |_| {}).w(84.).on_press(
                    |s: &mut State, tx: &mut rune::Tx| tx.copy(s.background.recovery.clone()),
                ))
                .child(
                    button(lang.text("Verwerfen"), false, |s| {
                        s.background.recovery.clear();
                        s.message.clear();
                    })
                    .w(88.),
                ),
        );
    }
    col().w_full().grow(1.).child(stage).child(strip)
}
fn style_row(s: &State, style: crate::indicator::Style, tick: u32, trigger: bool) -> El {
    let lang = s.desktop.language;
    let name = lang.text(style.name());
    let selected = s.background.style == style;
    let mark = if trigger {
        "⌄"
    } else if selected {
        "✓"
    } else {
        ""
    };
    row()
        .size(372., 44.)
        .items_center()
        .px(12.)
        .role(if trigger { "button" } else { "menuitem" })
        .focusable(true)
        .label(name)
        .cursor(rune::Cursor::Pointer)
        .fill(if trigger || selected {
            rgb(0xe0e1de)
        } else {
            paper()
        })
        .hover_fill(rgb(0xd5d6d2))
        .child(label(name, 13., 550., ink()))
        .child(crate::indicator::preview(style, lang, tick).absolute(74., 8.))
        .child(space())
        .child(label(mark, 16., 600., ink()))
}

pub(super) fn indicator_menu(s: &State, reduced: bool) -> El {
    use crate::indicator::Style;
    let tick = if reduced { 0 } else { s.desktop.preview_tick };
    let mut menu = col()
        .key("indicator-menu")
        .role("menu")
        .label(s.desktop.language.text("Aufnahmeanzeige"))
        .padding(1.)
        .gap(1.)
        .fill(ink())
        .transition(rune::Transition::none())
        .anchored_fit(
            "indicator-selector",
            rune::Side::Bottom,
            rune::Align::End,
            3.,
        )
        .modal(true, |s: &mut State| s.desktop.indicator_picker = false);
    for (style, key) in [
        (Style::Matrix, "indicator-matrix"),
        (Style::Lab, "indicator-lab"),
        (Style::Wave, "indicator-wave"),
    ] {
        menu = menu.child(style_row(s, style, tick, false).key(key).on_press(
            move |s: &mut State, tx: &mut rune::Tx| {
                tx.instant();
                if style.save().is_ok() {
                    s.background.style = style;
                    s.desktop.indicator_picker = false;
                } else {
                    s.message = "Anzeige nicht gespeichert".into();
                }
            },
        ));
    }
    menu
}

pub(super) fn led_page(s: &State, width: f32) -> El {
    let d = &s.desktop;
    let lang = d.language;
    let l = &d.lights;
    let profile = l.profiles[d.profile];
    let (mode, mask, pace, level) = profile[l.event];
    let mut preview = twin(s);
    if let Some((bits, _)) = lights::frame(profile[l.event], d.preview_tick.wrapping_mul(34)) {
        preview.fx = 128 | (bits & 15);
        preview.sample = 128 | (bits >> 4);
    }
    let mut left = col()
        .w(width * 0.43)
        .gap(1.)
        .child(
            row()
                .w_full()
                .items_center()
                .child(label(lang.text("Vorschau"), 14., 600., ink()))
                .child(space())
                .child(
                    button(
                        lang.text(if l.paused { "Weiter" } else { "Pause" }),
                        l.paused,
                        |s| s.desktop.lights.paused ^= true,
                    )
                    .w(78.),
                ),
        )
        .child(
            row()
                .w_full()
                .h(if width < 700. { 134. } else { 166. })
                .center()
                .child(
                    microphone(s, preview, accent(), [false, false]).scale(if width < 700. {
                        1.
                    } else {
                        1.25
                    }),
                ),
        );
    for (i, event) in lights::EVENTS.iter().enumerate() {
        let active = l.event == i;
        let color = if active { Color::WHITE } else { ink() };
        left = left.child(
            row()
                .key(format!("signal-{i}"))
                .w_full()
                .h(30.)
                .items_center()
                .gap(7.)
                .role("button")
                .label(lang.text(event).to_owned())
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State| s.desktop.lights.event = i)
                .fill(if active { ink() } else { paper() })
                .child(
                    col()
                        .w(4.)
                        .h(30.)
                        .fill(if active { accent() } else { rgb(0xd0d1cf) }),
                )
                .child(label(lang.text(event), 13., 550., color))
                .child(space())
                .child(label(
                    lang.text(lights::PATTERNS[profile[i].0 as usize]),
                    12.,
                    400.,
                    color,
                ))
                .child(col().w(1.)),
        );
    }
    let mut right = col().grow(1.).gap(5.).child(
        row()
            .w_full()
            .items_center()
            .child(label(lang.text("Muster"), 16., 600., ink()))
            .child(space())
            .child(
                button(lang.text("Profil zurücksetzen"), false, |s| {
                    s.edit_lights(|p, _| *p = lights::STANDARD)
                })
                .w(148.),
            ),
    );
    for (r, chunk) in lights::PATTERNS.chunks(3).enumerate() {
        let mut strip = row().w_full().gap(1.).fill(rgb(0xbcbeba));
        for (c, name) in chunk.iter().enumerate() {
            let i = (r * 3 + c) as u8;
            strip = strip.child(
                button(lang.text(name), mode == i, move |s| {
                    s.edit_lights(|p, e| p[e].0 = i)
                })
                .key(format!("pattern-{i}"))
                .w(1.)
                .grow(1.),
            );
        }
        right = right.child(strip);
    }
    right = right.child(line());
    for (bank, name) in ["FX", "SAM"].iter().enumerate() {
        let mut strip = row()
            .w_full()
            .items_center()
            .gap(3.)
            .child(label(name, 13., 600., ink()).w(50.));
        for i in 0..4 {
            let bit = 1 << (bank * 4 + i);
            let selected = mask & bit != 0;
            strip = strip.child(
                button(&format!("{name} {}", i + 1), selected, move |s| {
                    s.edit_lights(|p, e| {
                        if p[e].1 != bit {
                            p[e].1 ^= bit;
                        }
                        if matches!(p[e].0, 0 | 7) {
                            p[e].1 = bit;
                            p[e].0 = 1;
                        }
                    })
                })
                .key(format!("lamp-{bit}"))
                .w(1.)
                .grow(1.)
                .child(col().w_full().h(3.).fill(if selected {
                    if bank == 0 { accent() } else { Color::WHITE }
                } else {
                    rgb(0xcdcecb)
                })),
            );
        }
        right = right.child(strip);
    }
    right = right
        .child(line())
        .child(label(lang.text("Tempo"), 13., 600., ink()));
    let mut speeds = row().w_full().gap(2.);
    for (i, name) in ["Langsam", "Normal", "Schnell"].iter().enumerate() {
        speeds = speeds.child(
            button(lang.text(name), pace == i as u8, move |s| {
                s.edit_lights(|p, e| p[e].2 = i as u8)
            })
            .w(1.)
            .grow(1.),
        );
    }
    right = right
        .child(speeds)
        .child(label(lang.text("Helligkeit"), 13., 600., ink()));
    let mut levels = row().w_full().gap(2.);
    for i in 1..=4 {
        levels = levels.child(
            button(&format!("{} %", i * 25), level == i, move |s| {
                s.edit_lights(|p, e| p[e].3 = i)
            })
            .w(1.)
            .grow(1.),
        );
    }
    right = right.child(levels).child(
        label(
            lang.text(if l.failed {
                "Profil konnte nicht gespeichert werden"
            } else {
                "Vorschau · Änderungen automatisch gespeichert"
            }),
            12.,
            450.,
            ink(),
        )
        .w_full()
        .wrap(),
    );
    col()
        .w_full()
        .grow(1.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            row()
                .w_full()
                .padding(12.)
                .gap(14.)
                .child(left)
                .child(col().w(1.).h(420.).fill(ink()))
                .child(right),
        )
}
pub(super) fn settings(s: &State) -> El {
    let lang = s.desktop.language;
    let mut languages = row()
        .w_full()
        .items_center()
        .gap(2.)
        .child(label(lang.text("Sprache"), 15., 550., ink()))
        .child(space());
    for (language, name, key) in [
        (Language::German, "Deutsch", "language-de"),
        (Language::English, "English", "language-en"),
    ] {
        languages = languages.child(
            button(name, lang == language, move |s| s.set_language(language))
                .key(key)
                .w(90.),
        );
    }
    let styles = row()
        .w_full()
        .items_center()
        .gap(2.)
        .child(label(lang.text("Aufnahmeanzeige"), 15., 550., ink()))
        .child(space())
        .child(
            style_row(s, s.background.style, 0, true)
                .key("indicator-selector")
                .on_press(|s: &mut State| s.desktop.indicator_picker = true),
        );
    let mut sheet = col()
        .w_full()
        .grow(1.)
        .padding(21.)
        .gap(10.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(label(lang.text("Einstellungen"), 22., 500., ink()))
        .child(line())
        .child(languages)
        .child(line())
        .child(styles)
        .child(line())
        .child(
            row()
                .items_center()
                .w_full()
                .child(
                    col()
                        .gap(3.)
                        .child(label(lang.text("Hintergrunddiktat"), 15., 550., ink()))
                        .child(label(
                            lang.text(if s.background.permitted {
                                "In ein Textfeld klicken · Griff halten und loslassen"
                            } else {
                                "Bedienungshilfen für Walkie erlauben"
                            }),
                            12.,
                            400.,
                            rgb(0x535550),
                        )),
                )
                .child(space())
                .child(if s.background.permitted {
                    label(lang.text("Bereit"), 14., 550., ink())
                } else {
                    button(lang.text("Erlauben …"), true, |s| {
                        if !cfg!(test) {
                            focus::request_permission();
                            s.refresh_permission();
                        }
                    })
                    .key("allow-insertion")
                    .w(112.)
                }),
        )
        .child(line());
    for (i, (name, detail, on)) in [
        (
            "Letzte Aufnahme behalten",
            "Ein USB-Diktat im RAM fürs Audio-Labor",
            s.lab_audio.enabled,
        ),
        (
            "RAW",
            "Original-WAV lokal speichern, ohne Transkription",
            s.raw,
        ),
        (
            "Debug",
            "Audio, Sensorwerte und Einstellungen lokal speichern",
            s.debug,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        sheet = sheet
            .child(
                row()
                    .items_center()
                    .w_full()
                    .child(
                        col()
                            .gap(3.)
                            .child(label(lang.text(name), 15., 550., ink()))
                            .child(label(lang.text(detail), 12., 400., rgb(0x535550))),
                    )
                    .child(space())
                    .child(
                        button(
                            lang.text(if on { "An" } else { "Aus" }),
                            false,
                            move |s| match i {
                                0 => s.lab_action("p"),
                                1 => s.toggle_mode(true),
                                _ => s.toggle_mode(false),
                            },
                        )
                        .w(54.)
                        .fill(if on { accent() } else { rgb(0xdcded9) }),
                    ),
            )
            .child(line());
    }
    sheet
        .child(battery_options(s, ink()))
        .child(line())
        .child(
            row()
                .w_full()
                .items_center()
                .child(label(
                    lang.text("OpenCode · Persönliche Sitzungen"),
                    14.,
                    500.,
                    ink(),
                ))
                .child(space())
                .child(
                    button(lang.text("Aktualisieren"), false, |s| {
                        s.navigate(0);
                        s.tap("a")
                    })
                    .w(105.),
                ),
        )
        .child(
            label(&lang.message(&s.message), 12., 500., ink())
                .w_full()
                .wrap(),
        )
}
