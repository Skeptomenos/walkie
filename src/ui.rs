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
    mic.child(front).child(
        col()
            .absolute(-25., if top { 78. } else { 13. })
            .size(26., 26.)
            .center()
            .key("dictate")
            .role("button")
            .label("Hex-Diktat")
            .help("Halten · Hex-Standardmikrofon. Für USB den echten Griff drücken.")
            .cursor(rune::Cursor::Pointer)
            .on_pressing_change(|s: &mut State, down, tx| {
                if down && matches!(s.phase, Phase::Idle) && !s.background.active && !s.pressed(" ")
                {
                    let event = KeyEvent {
                        key: Key::Text(" ".into()),
                        mods: Default::default(),
                    };
                    s.down(&event);
                    s.held.retain(|k| k != &event.key);
                    s.mouse_key = Some(" ");
                } else if !down && s.mouse_key == Some(" ") {
                    s.mouse_key = None;
                    s.release();
                }
                tx.instant();
            })
            .child(rune::icon(MICROPHONE, 18.).color(if twin.grip > 0.3 {
                orange
            } else {
                rgb(0xe8e7e2)
            })),
    )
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
        |v| format!("{:.2} V", v as f32 / 1000.).replace('.', ","),
    );
    let mut body = row()
        .size(24., 13.)
        .padding(2.)
        .gap(1.)
        .radius(2.)
        .fill(color);
    if let Some(count) = bars {
        for i in 0..4 {
            body = body.child(col().grow(1.).h(9.).fill(if i < count {
                color
            } else {
                rgb(0x242522)
            }));
        }
    } else {
        body = body.child(
            col()
                .grow(1.)
                .h(9.)
                .center()
                .fill(rgb(0x242522))
                .child(label("?", 9., 600., color)),
        );
    }
    let mut button = row()
        .key("battery")
        .items_center()
        .h(20.)
        .role("button")
        .label("Batterietyp")
        .help(format!(
            "2 × AAA · {} · {} · Schätzung ohne Last · Klicken zum Ändern",
            s.battery_kind.name(),
            voltage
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
                .label(kind.name())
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
                    kind.name(),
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
        .label("USB-Pegel · Griff loslassen · Esc bricht ab")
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

fn lab_controls(lab: &crate::Lab) -> El {
    let mut keys = row().w_full().gap(10.);
    for (key, name, caption) in [
        (
            "p",
            if lab.enabled { "RAM an" } else { "RAM aus" },
            "P · Puffer",
        ),
        ("v", "A / B", "V · Vergleich"),
        ("w", "WAV", "W · Sichern"),
    ] {
        let enabled = key == "p" || lab.clip.is_some() && lab.pending.is_none();
        let active = key == "p" && lab.enabled;
        let ink = rgb(0x191a18);
        keys = keys.child(
            col()
                .grow(1.)
                .items_center()
                .gap(8.)
                .role("button")
                .label(caption)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State| s.lab_action(key))
                .child(key_surface(
                    if active { rgb(0xff6020) } else { rgb(0xfaf9f5) },
                    if active { rgb(0xb54112) } else { rgb(0xa6a59f) },
                    false,
                    label(name, 14., 650., ink.alpha(if enabled { 1. } else { 0.4 })),
                ))
                .child(label(caption, 12., 550., ink)),
        );
    }
    keys
}

pub(super) fn view(s: &State, _: &mut Cx<State>) -> El {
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
    if matches!(&s.phase,Phase::Usb(_,u) if u.active) {
        footer = waveform(s, orange);
    } else if matches!(s.phase, Phase::Draft(..)) {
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
                        .child(label("walkie", 27., 700., ink))
                        .child(if s.lab_audio.enabled {
                            label(" RAM", 10., 650., rgb(0x983606))
                        } else {
                            col()
                        }),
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
                if s.lab() && !s.lab_audio.report.is_empty() {
                    col()
                        .w_full()
                        .grow(1.)
                        .min_h(0.)
                        .padding(16.)
                        .gap(10.)
                        .fill(rgb(0x242522))
                        .child(label(
                            &s.lab_audio
                                .clip
                                .as_ref()
                                .map(|c| c.describe())
                                .unwrap_or_default(),
                            13.,
                            550.,
                            orange,
                        ))
                        .child(
                            col()
                                .grow(1.)
                                .min_h(0.)
                                .w_full()
                                .scroll(ScrollSpec {
                                    stick_bottom: false,
                                })
                                .child(
                                    label(&s.lab_audio.report, 15., 400., Color::WHITE)
                                        .w_full()
                                        .wrap(),
                                ),
                        )
                        .child(label("Esc · Messung     L · Diktat", 12., 500., muted))
                } else {
                    panel.display()
                }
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
                            ))
                            .child(battery_control(s, muted)),
                    )
                    .child(if s.battery_menu {
                        battery_options(s, muted)
                    } else if s.sensors.as_ref().is_some_and(|p| p.battery.critical) {
                        label(
                            if s.battery_kind == battery::Kind::Nimh {
                                "Akkus laden"
                            } else {
                                "Batterien prüfen"
                            },
                            13.,
                            600.,
                            rgb(0xff6756),
                        )
                    } else {
                        col().h(0.)
                    })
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
                if s.lab() {
                    lab_controls(&s.lab_audio)
                } else {
                    panel.buttons()
                }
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
