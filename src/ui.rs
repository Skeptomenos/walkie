use super::*;
pub(super) fn rgb(hex: u32) -> Color {
    let channel = |n: u32| ((n & 255) as f32 / 255.).powf(2.2);
    Color {
        r: channel(hex >> 16),
        g: channel(hex >> 8),
        b: channel(hex),
        a: 1.,
    }
}

pub(super) fn label(value: &str, size: f32, weight: f32, color: Color) -> El {
    text(value.to_owned())
        .font(TextStyle::new(size, weight))
        .color(color)
}

const MIC_RADIUS: f32 = 1.5;
fn hold_mic(s: &mut State, down: bool, tx: &mut rune::Tx) {
    if down && matches!(s.phase, Phase::Idle) && !s.background.active && !s.pressed(" ") {
        s.tap(" ");
        if matches!(s.phase, Phase::Recording(..)) {
            s.mouse_key = Some(" ")
        }
    } else if !down && s.mouse_key == Some(" ") {
        s.mouse_key = None;
        s.release();
    }
    tx.instant();
}

fn microphone(s: &State, twin: monitor::Twin, orange: Color, [top, bottom]: [bool; 2]) -> El {
    let part =
        |x, y, w, h, radius, color| col().absolute(x, y).size(w, h).radius(radius).fill(color);
    let control = matches!(s.desktop.page, 1 | 5);
    let lang = s.desktop.language;
    let shell = rgb(0xece8e4);
    let metal = rgb(0x89898b);
    let grip =
        part(8. + 6. * twin.grip, 18., 25., 70., 2., orange).rotate(-0.28 + 0.24 * twin.grip);
    let mut mic = col()
        .size(102., 121.)
        .label("EP–2350 FX–MIC")
        .child(if control {
            grip
        } else {
            grip.role("button")
                .label(lang.text("Griff"))
                .help(lang.text("Halten · Hex-Standardmikrofon"))
                .cursor(rune::Cursor::Pointer)
                .on_press(|_: &mut State| {})
                .on_pressing_change(hold_mic)
        });
    for ((y, color), pressed) in [(14., orange), (42., shell), (89., metal)]
        .into_iter()
        .zip(twin.buttons)
    {
        mic = mic.child(
            part(
                if pressed { 87. } else { 92. },
                y,
                9.,
                11.,
                1.6,
                if y == 42. { rgb(0x454642) } else { color },
            )
            .child(part(0.55, 0.55, 7.9, 9.9, 1., color))
            .child(part(2., 1., 6., 1., 0.5, Color::WHITE.alpha(0.35))),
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
        if control {
            return el;
        }
        el.key(["grille", "lid"][i])
            .role("button")
            .label(lang.text(name))
            .help(lang.text(name))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut State| s.covers_off[i] = !s.covers_off[i])
    };
    let mut lid = part(
        if bottom { 115. } else { 0. },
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
        (9., twin.fx, rgb(0xff371a)),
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
            let lit = if count & 128 != 0 {
                count & (1 << j) != 0
            } else {
                j < count
            };
            let brightness = if s.desktop.page == 5 && count & 128 != 0 {
                let d = &s.desktop;
                f32::from(d.lights.profiles[d.profile][d.lights.event].3) / 4.
            } else {
                1.
            };
            front = front
                .child(part(
                    62.5,
                    top - 1.6,
                    7.,
                    7.,
                    3.5,
                    light.alpha(if lit { 0.32 * brightness } else { 0. }),
                ))
                .child(part(
                    63.9,
                    top - 0.2,
                    4.2,
                    4.2,
                    2.1,
                    if lit {
                        light.alpha(brightness.sqrt())
                    } else {
                        rgb(0x505054)
                    },
                ));
        }
    }
    // Let the previous labels fade before the hardware crosses them.
    use rune::{AnimExt, Curve, Easing, Transition};
    let flight = Curve::tween(0.22, Easing::EASE_IN_OUT).delay(0.065);
    let caption = |el: El| {
        el.transition(Transition::opacity()).transition_motion(
            Curve::tween(0.10, Easing::EASE_OUT).delay(0.255),
            Curve::tween(0.065, Easing::EASE_OUT),
        )
    };
    mic = col()
        .size(102., 121.)
        .child(mic.child(front).matched("fx-mic").matched_motion(flight));
    let caption_color = rgb(0x51534f);
    if s.desktop.page == 5 {
        return mic;
    }
    let caption_size = 7.25;
    for (i, key) in s.desktop.keys().into_iter().enumerate() {
        let name = lang.text(controls::ACTIONS[key]);
        let y = [19.5, 47.5, 94.5][i];
        let button = if control {
            let active = s.desktop.drop_target == Some(i);
            let mut slot = row()
                .absolute(94., y - 10.)
                .size(119., 20.)
                .items_center()
                .gap(4.);
            if s.desktop.dragging.is_some() || s.desktop.selected.is_some() {
                slot = slot.child(
                    col()
                        .key("target-highlight")
                        .absolute(8., 0.)
                        .size(110., 20.)
                        .radius(2.)
                        .fill(if active { orange } else { rgb(0xffe0cf) }),
                );
            }
            slot.child(col().w(5.))
                .child(
                    col()
                        .size(17., 17.)
                        .center()
                        .fill(rgb([0xff6020, 0xffffff, 0x939597][i]))
                        .child(rune::icon(action_icon(key), 12.).color(ink())),
                )
                .child(label(
                    name,
                    caption_size,
                    450.,
                    if active { ink() } else { caption_color },
                ))
        } else {
            row()
                .absolute(94., y - 9.)
                .size(30., 18.)
                .items_center()
                .child(col().w(11.))
                .child(rune::icon(action_icon(key), 12.).color(ink()))
        };
        mic = mic.child(
            caption(button)
                .key(format!("binding-{i}"))
                .role("button")
                .label(name)
                .help(name)
                .cursor(rune::Cursor::Pointer)
                .on_pressing_change(move |s: &mut State, down, tx| {
                    let key = ["a", "s", "d"][i];
                    if down {
                        s.mouse_key = Some(key)
                    } else if s.mouse_key == Some(key) {
                        s.mouse_key = None
                    }
                    tx.instant();
                })
                .on_payload_hover(move |s: &mut State, hover, tx| {
                    if hover.over() {
                        s.desktop.drop_target = Some(i)
                    } else if s.desktop.drop_target == Some(i) {
                        s.desktop.drop_target = None
                    }
                    tx.instant();
                })
                .on_payload_drop_as(move |s: &mut State, a: &usize, _, _| s.assign(i, *a))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.action(i, tx)),
        );
    }
    if control {
        return mic.child(
            caption(col())
                .key("fixed-grip")
                .absolute(-46., 15.)
                .size(40., 22.)
                .center()
                .gap(1.)
                .child(rune::icon(MICROPHONE, 10.).color(ink()))
                .child(label(
                    lang.text("Aufnahme"),
                    caption_size,
                    450.,
                    caption_color,
                )),
        );
    }
    mic.child(
        caption(col())
            .absolute(-25., if top { 78. } else { 13. })
            .size(26., 26.)
            .center()
            .key("dictate")
            .role("button")
            .label(lang.text("Hex-Diktat"))
            .help(lang.text("Halten · Hex-Standardmikrofon. Für USB den echten Griff drücken."))
            .cursor(rune::Cursor::Pointer)
            .on_press(|_: &mut State| {})
            .on_pressing_change(hold_mic)
            .child(rune::icon(MICROPHONE, 13.).color(if twin.grip > 0.3 { orange } else { ink() })),
    )
}

macro_rules! symbol {
    ($name:literal,$path:literal) => {
        &rune::Icon { name:$name, view:24., body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#) }
    };
}
const MICROPHONE: &rune::Icon = symbol!(
    "walkie-mic",
    "M9 5A3 3 0 0 1 15 5V12A3 3 0 0 1 9 12Z M5 10V12A7 7 0 0 0 19 12V10 M12 19V22 M9 22H15"
);

fn battery_control(s: &State, muted: Color) -> El {
    let gauge = s.sensors.as_ref().map(|p| &p.battery);
    let mv = gauge.and_then(|g| g.mv);
    let critical = gauge.is_some_and(|g| g.critical);
    let bars = mv.and_then(|v| s.battery_kind.bars(v));
    let color = if critical {
        rgb(0xff6756)
    } else if bars.is_some_and(|b| b <= 1) {
        rgb(0xff994d)
    } else {
        muted
    };
    let voltage = mv.map_or_else(
        || "—".to_string(),
        |v| {
            let value = format!("{:.2} V", v as f32 / 1000.);
            if s.desktop.language == Language::German {
                value.replace('.', ",")
            } else {
                value
            }
        },
    );
    let mut body = row()
        .size(24., 13.)
        .padding(2.)
        .gap(1.)
        .radius(2.)
        .fill(color);
    if let Some(count) = bars {
        for i in 0..4 {
            body = body.child(
                col()
                    .grow(1.)
                    .h(9.)
                    .fill(if i < count { color } else { paper() }),
            );
        }
    } else {
        body = body.child(
            col()
                .grow(1.)
                .h(9.)
                .center()
                .fill(paper())
                .child(label("?", 9., 600., color)),
        );
    }
    let mut button = row()
        .key("battery")
        .items_center()
        .h(20.)
        .role("button")
        .label(s.desktop.language.text("Batterietyp"))
        .help(format!(
            "2 × AAA · {} · {} · {}",
            s.desktop.language.text(s.battery_kind.name()),
            voltage,
            s.desktop
                .language
                .text("Schätzung ohne Last · Klicken zum Ändern")
        ))
        .cursor(rune::Cursor::Pointer)
        .on_press(|s: &mut State| s.battery_menu = !s.battery_menu)
        .child(body)
        .child(col().size(2., 6.).fill(color));
    if bars.is_none() || critical {
        button = button.child(label(&format!("  {voltage}"), 12., 550., color));
    }
    button
}

fn battery_options(s: &State, muted: Color) -> El {
    let mut options = row()
        .w_full()
        .items_center()
        .gap(6.)
        .child(label("AAA", 12., 600., muted));
    for kind in battery::Kind::ALL {
        options = options.child(
            col()
                .grow(1.)
                .h(28.)
                .radius(3.)
                .center()
                .fill(if s.battery_kind == kind {
                    rgb(0xff6020)
                } else {
                    rgb(0x454642)
                })
                .role("button")
                .label(s.desktop.language.text(kind.name()))
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State| {
                    if kind.save().is_err() {
                        s.message = "Batterietyp nicht gespeichert".into();
                        return;
                    }
                    s.battery_kind = kind;
                    if let Some(panel) = &mut s.sensors {
                        panel.battery.critical = false;
                        panel.battery.check(kind);
                    }
                    s.battery_menu = false;
                })
                .child(label(
                    s.desktop.language.text(kind.name()),
                    12.,
                    600.,
                    if s.battery_kind == kind {
                        rgb(0x181916)
                    } else {
                        Color::WHITE
                    },
                )),
        );
    }
    options
}
pub(super) fn key_surface(face: Color, edge: Color, pressed: bool, content: El) -> El {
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

fn waveform(s: &State, orange: Color) -> El {
    let mut bars = row().items_center().gap(1.).grow(1.).h(24.);
    let peaks = std::iter::repeat_n(0, 52 - s.envelope.len()).chain(s.envelope.iter().copied());
    for peak in peaks {
        let db = 20. * (f32::from(peak.max(1)) / 32768.).log10();
        let height = 1. + 23. * ((db + 66.) / 66.).clamp(0., 1.);
        let color = match peak {
            32767.. => Color::WHITE,
            0..=16 => rgb(0x646660),
            _ => orange,
        };
        bars = bars.child(
            col()
                .w(1.)
                .grow(1.)
                .h(height.round())
                .radius(1.)
                .fill(color),
        );
    }
    let recent = s.envelope.iter().rev().take(6).copied().max().unwrap_or(0);
    let level = match recent {
        0 => "−∞ dBFS".into(),
        32767.. => "CLIP".into(),
        _ => format!("{:.0} dBFS", 20. * (f32::from(recent) / 32768.).log10()),
    };
    row()
        .w_full()
        .h(24.)
        .items_center()
        .gap(10.)
        .label(
            s.desktop
                .language
                .text("USB-Pegel · Griff loslassen · Esc bricht ab"),
        )
        .child(bars)
        .child(
            label(
                &level,
                12.,
                550.,
                if recent >= 32767 {
                    Color::WHITE
                } else {
                    orange
                },
            )
            .w(66.),
        )
}

mod desktop;
use desktop::*;
const TRANSCRIPT_HEIGHT: f32 = 100.;
const LAB_INSET: f32 = 14.;
const LAB_GAP: f32 = 9.;
const LAB_TOOL_HEIGHT: f32 = 33.;

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    if matches!(s.desktop.page, 7 | 8) {
        return crate::indicator::states(cx.is_reduced_motion(), s.desktop.page == 8);
    }
    let (width, height) = cx.window_size();
    let muted = rgb(0xc3c6bc);
    let orange = rgb(0xff6020);

    let recording =
        matches!(s.phase, Phase::Recording(..)) || matches!(&s.phase,Phase::Usb(_,u) if u.active);
    let (status, draft) = match &s.phase {
        Phase::Idle if s.standby.as_ref().is_some_and(|u| u.ready) => ("USB · bereit", ""),
        Phase::Idle if s.standby.is_some() => ("USB …", ""),
        Phase::Idle => ("", ""),
        Phase::Loading => ("Suche …", ""),
        Phase::Usb(_, u) => (
            if u.active && s.transport.load(std::sync::atomic::Ordering::Relaxed) == 1 {
                "REC ∞"
            } else if u.active {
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
    let preview = col().key("preview").w_full().grow(1.).min_h(0.);
    let choosing = s.choosing && !s.pressed("s") && matches!(s.phase, Phase::Idle);
    let preview = if choosing {
        let mut items = preview
            .fill(rgb(0x242522))
            .padding(12.)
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
    } else {
        home(s, status, draft, width, height, recording)
    };
    // Keep toolbars separate so they clear before the next heading appears,
    // while the large, dark display can change brightness more gradually.
    let body = col().key("body").w_full().grow(1.).min_h(0.);
    let panel = match s.desktop.page {
        1 => body.child(page_transition(control_center(s, width), "control-center")),
        2 => {
            let sheet = body
                .padding(LAB_INSET)
                .gap(LAB_GAP)
                .child(lab_transition(lab_tools(s).h(LAB_TOOL_HEIGHT), "lab-tools"));
            if s.lab_audio.playback_view {
                sheet.child(page_transition(lab_clip(s), "clip-page"))
            } else if let Some(p) = &s.sensors {
                let edge = Some(LAB_INSET);
                sheet
                    .child(monitor_background().pin(
                        edge,
                        Some(LAB_INSET + LAB_TOOL_HEIGHT + LAB_GAP),
                        edge,
                        edge,
                    ))
                    .child(lab_transition(
                        p.display(s.desktop.language),
                        "audio-content",
                    ))
            } else {
                sheet
            }
        }
        3 => {
            if let Some(p) = &s.sensors {
                body.padding(LAB_INSET)
                    .gap(12.)
                    .child(monitor_background().w_full().grow(1.).child(lab_transition(
                        p.display(s.desktop.language),
                        "sensor-content",
                    )))
                    .child(page_transition(
                        p.buttons(s.desktop.language),
                        "sensor-buttons",
                    ))
            } else {
                body
            }
        }
        4 => body.child(page_transition(settings(s), "settings-page")),
        5 => body.child(page_transition(led_page(s, width), "led-page")),
        6 => body.child(page_transition(history_page(s, width), "history-page")),
        _ => body.child(page_transition(preview, "microphone-page")),
    };
    let display = match s.desktop.page {
        0 => !choosing,
        2 => !s.lab_audio.playback_view && s.sensors.is_some(),
        _ => false,
    };
    let root = col()
        .key("walkie")
        .w_full()
        .h_full()
        .fill(rgb(0xf0f1ef))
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
                s.desktop.indicator_picker = false;
                s.held.clear();
                s.mouse_key = None;
                if !s.background.active {
                    s.release();
                }
            }
        })
        .child(display_backing(width, height, display))
        .child(header(s, width))
        .child(menu(s))
        .child(tabs(s))
        .child(panel);
    if s.desktop.page == 4 && s.desktop.indicator_picker {
        root.child(indicator_menu(s, cx.is_reduced_motion()))
    } else {
        root
    }
}

// Keep the intersection of the transcript and live meter dark while their
// contents crossfade. Stay inside the meter's rounded bottom corners.
fn display_backing(width: f32, height: f32, visible: bool) -> El {
    use rune::{AnimExt, Curve, Easing};
    // On other routes, change the backing while the display covers it.
    let fade = if visible {
        Curve::tween(0.12, Easing::EASE_IN).delay(0.215)
    } else {
        Curve::tween(0.06, Easing::EASE_OUT).into()
    };
    col()
        .key("display-backing")
        .absolute(LAB_INSET, height - TRANSCRIPT_HEIGHT)
        .size(width - 2. * LAB_INSET, TRANSCRIPT_HEIGHT - LAB_INSET)
        .radius(5.)
        .fill(rgb(0x242522))
        .opacity(if visible { 1. } else { 0. })
        .opacity_motion(fade)
}

fn monitor_background() -> El {
    // The meter changes most of the window's luminance. Spread that change
    // evenly, with short ramps at both ends. The two instrument tabs share it.
    let fade = rune::Curve::tween(0.34, rune::Easing::cubic(0.24, 0., 0.76, 1.));
    col()
        .key("monitor")
        .radius(2.)
        .fill(rgb(0x242522))
        .transition(rune::Transition::opacity())
        .transition_motion(fade, fade)
}

// Lab controls and readings occupy the same lines as the settings headings.
// Change them near the midpoint of the display fade, with no text travel.
fn lab_transition(panel: El, key: &'static str) -> El {
    use rune::{AnimExt, Curve, Easing};
    panel
        .key(key)
        .transition(rune::Transition::opacity())
        .transition_motion(
            Curve::tween(0.17, Easing::EASE_IN_OUT).delay(0.15),
            Curve::tween(0.085, Easing::EASE_IN_OUT),
        )
}

fn page_transition(panel: El, key: &'static str) -> El {
    use rune::{AnimExt, Curve, Easing};
    // Let outgoing text clear before the new labels become legible.
    panel
        .key(key)
        .transition(rune::Transition::opacity())
        .transition_motion(
            Curve::tween(0.23, Easing::EASE_IN_OUT).delay(0.035),
            Curve::tween(0.17, Easing::EASE_IN_OUT),
        )
}
