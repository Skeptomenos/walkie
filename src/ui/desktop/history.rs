use super::*;
use crate::history::Action;

fn short(value: &str, limit: usize) -> String {
    let mut chars = value.lines().next().unwrap_or("").trim().chars();
    let mut line: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        line.push('…')
    }
    line
}

pub(in crate::ui) fn history_page(s: &State, width: f32) -> El {
    let h = &s.history;
    let lang = s.desktop.language;
    let muted = rgb(0x575953);
    let pale = rgb(0xc3c6bc);
    let busy = s.history_busy();
    let key = |title: &str, action: Action, enabled: bool| {
        if enabled && !busy {
            button(title, false, move |s| s.history_action(action))
        } else {
            col()
                .h(33.)
                .center()
                .fill(paper())
                .child(label(title, 13., 500., rgb(0x767873)))
        }
    };
    let mut list = col().w_full().grow(1.).min_h(0.).scroll(ScrollSpec {
        stick_bottom: false,
    });
    for (i, e) in h.rows.iter().enumerate() {
        let selected = i == h.selected;
        let color = if selected { Color::WHITE } else { ink() };
        let detail = if selected { pale } else { muted };
        let title = if e.text.is_empty() {
            lang.text(&e.status)
        } else {
            &e.text
        };
        let time = e.time();
        let name = format!("{} · {}", time, e.target);
        let item =
            col()
                .key(format!("take-{}", e.id))
                .role("button")
                .label(name)
                .cursor(rune::Cursor::Pointer)
                .w_full()
                .h(57.)
                .padding(9.)
                .gap(5.)
                .fill(if selected { ink() } else { paper() })
                .on_press(move |s: &mut State| {
                    if !s.history_busy() {
                        s.history.select(i)
                    }
                })
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(6.)
                        .child(col().size(7., 7.).radius(4.).fill(
                            if !e.error.is_empty() || selected {
                                accent()
                            } else {
                                rgb(0xa6a8a2)
                            },
                        ))
                        .child(label(&time, 12., 550., detail))
                        .child(space())
                        .child(label(&e.length(), 12., 500., detail)),
                )
                .child(label(
                    &short(title, if width < 720. { 20 } else { 26 }),
                    13.,
                    500.,
                    color,
                ));
        list = list.child(item).child(line());
    }
    let mut rail = col()
        .w((width * 0.32).clamp(196., 275.))
        .h_full()
        .fill(paper())
        .child(
            row()
                .items_center()
                .h(44.)
                .padding(10.)
                .w_full()
                .child(label(lang.text("Diktate"), 15., 600., ink()))
                .child(space())
                .child(label(
                    &format!("{:02} / 10", h.rows.len()),
                    13.,
                    550.,
                    muted,
                )),
        )
        .child(line())
        .child(list)
        .child(line());
    let mut days = row().w_full().gap(1.).fill(ink());
    for (d, name) in [(0, "10×"), (1, "1 T"), (7, "7 T"), (30, "30 T")] {
        days = days.child(
            button(
                lang.text(name),
                h.retention.unwrap_or(h.days) == d,
                move |s| s.history_action(Action::Days(d)),
            )
            .w(1.)
            .grow(1.),
        );
    }
    rail = rail
        .child(
            label(lang.text("Aufbewahrung · max. 10"), 12., 500., muted)
                .mt(7.)
                .h(23.),
        )
        .child(days);
    let mut detail = col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(15.)
        .gap(10.)
        .fill(paper());
    if let Some(e) = h.rows.get(h.selected) {
        let status = lang.text(&e.status);
        let mut screen = col()
            .w_full()
            .min_h(0.)
            .grow(1.)
            .fill(ink())
            .radius(3.)
            .padding(14.)
            .gap(10.)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(col().size(8., 8.).radius(4.).fill(accent()))
                    .child(label(&short(&e.target, 22), 16., 600., Color::WHITE))
                    .child(space())
                    .child(label(status, 13., 550., pale)),
            );
        if e.audio {
            let mut bars = row().items_center().w_full().h(38.).gap(2.);
            for &v in &e.waveform {
                bars = bars.child(
                    col()
                        .w(1.)
                        .grow(1.)
                        .h((2. + f32::from(v).sqrt() * 5.).min(38.))
                        .fill(if v == 255 { Color::WHITE } else { accent() }),
                );
            }
            let level = 20. * (f32::from(e.peak.max(1)) / 32768.).log10();
            let quality = if e.clipped > 0 {
                lang.text("Übersteuert").to_owned()
            } else if e.peak > 0 {
                format!("{level:.1} dBFS")
            } else {
                "—".into()
            };
            screen = screen.child(bars).child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.)
                    .child(label(&e.length(), 13., 550., Color::WHITE))
                    .child(label(&quality, 12., 500., pale))
                    .child(space())
                    .child(label(
                        &format!(
                            "{} {}",
                            e.gaps,
                            if e.gaps == 1 && lang == crate::language::Language::English {
                                "dropout"
                            } else {
                                lang.text("Aussetzer")
                            }
                        ),
                        12.,
                        500.,
                        pale,
                    )),
            );
        } else {
            screen = screen.child(label(lang.text("Nur Text · Hex"), 12., 500., pale));
        }
        screen = screen
            .child(col().w_full().h(1.).fill(rgb(0x545650)))
            .child(
                col()
                    .key(format!("transcript-{}", e.id))
                    .grow(1.)
                    .min_h(0.)
                    .w_full()
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(
                        label(
                            if e.text.is_empty() {
                                lang.text("Kein Transkript")
                            } else {
                                &e.text
                            },
                            16.,
                            400.,
                            Color::WHITE,
                        )
                        .w_full()
                        .wrap(),
                    ),
            );
        if !e.error.is_empty() {
            screen = screen.child(
                label(&lang.message(&e.error), 13., 500., accent())
                    .w_full()
                    .wrap(),
            );
        }
        detail = detail.child(screen);
        if !e.text.is_empty() {
            detail = detail.child(
                key(
                    lang.text(if e.failed_paste {
                        "Fehlermarkierung entfernen"
                    } else {
                        "Einfügen fehlgeschlagen"
                    }),
                    Action::Feedback,
                    true,
                )
                .w_full()
                .fill(if e.failed_paste { accent() } else { paper() }),
            );
        }
        let play = if h.playing.is_some() {
            "Stopp"
        } else {
            "Anhören"
        };
        let insert = match s.background.replay_label() {
            Some(target) => format!("{} → {}", lang.text("Einfügen"), short(&target, 13)),
            None => lang.text("Einfügen").to_owned(),
        };
        let mut controls = row()
            .w_full()
            .gap(1.)
            .fill(ink())
            .child(key(lang.text(play), Action::Play, e.audio).w(86.))
            .child(
                key(lang.text("Neu transkribieren"), Action::Retry, e.audio)
                    .w(1.)
                    .grow(1.),
            );
        if h.confirm == Some(e.id) {
            controls = controls
                .child(key(lang.text("Abbrechen"), Action::Cancel, true).w(87.))
                .child(
                    key(lang.text("Löschen?"), Action::Delete, true)
                        .fill(accent())
                        .w(87.),
                );
        } else {
            controls = controls.child(key(lang.text("Löschen"), Action::Delete, true).w(88.));
        }
        detail = detail.child(
            col()
                .w_full()
                .gap(1.)
                .fill(ink())
                .child(col().h(1.))
                .child(controls)
                .child(col().h(1.)),
        );
        let copy = if !e.text.is_empty() && !busy {
            button(lang.text("Kopieren"), true, |_| {}).on_press(
                |s: &mut State, tx: &mut rune::Tx| {
                    if let Some(e) = s.history.rows.get(s.history.selected) {
                        tx.copy(e.text.clone());
                        s.history.note = "Kopiert".into();
                    }
                },
            )
        } else {
            col().center().h(33.).fill(paper()).child(label(
                lang.text("Kopieren"),
                13.,
                500.,
                muted,
            ))
        };
        detail = detail.child(
            row().w_full().gap(7.).child(copy.w(118.)).child(
                key(&insert, Action::Insert, !e.text.is_empty())
                    .key("history-insert")
                    .fill(if busy || e.text.is_empty() {
                        paper()
                    } else {
                        accent()
                    })
                    .grow(1.),
            ),
        );
    } else {
        detail = detail.child(
            col()
                .grow(1.)
                .w_full()
                .center()
                .gap(10.)
                .fill(ink())
                .radius(3.)
                .child(label(
                    lang.text("Noch keine Diktate"),
                    20.,
                    550.,
                    Color::WHITE,
                ))
                .child(label(
                    lang.text("Zum Aufnehmen den Griff drücken."),
                    14.,
                    450.,
                    pale,
                )),
        );
    }
    if h.retention.is_some() {
        detail = detail.child(
            row()
                .w_full()
                .items_center()
                .gap(4.)
                .child(
                    label(
                        lang.text(if h.retention == Some(0) {
                            "Nur die letzten zehn behalten?"
                        } else {
                            "Ältere Diktate löschen?"
                        }),
                        13.,
                        500.,
                        ink(),
                    )
                    .grow(1.),
                )
                .child(key(lang.text("Abbrechen"), Action::Cancel, true).w(82.))
                .child(
                    key(lang.text("Anwenden"), Action::Apply, true)
                        .w(84.)
                        .fill(accent()),
                ),
        );
    } else {
        let note = if h.note.is_empty() {
            "Lokal · Diagnose separat bis zu 30 Tage · 20 MB"
        } else {
            &h.note
        };
        detail = detail.child(label(&lang.message(note), 12., 500., muted).w_full().wrap());
    }
    row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(rail)
        .child(col().w(1.).h_full().fill(ink()))
        .child(detail)
}
