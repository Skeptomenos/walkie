use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct Attempt {
    app: Option<String>,
    method: Option<String>,
    outcome: Option<Outcome>,
    replay: bool,
    confirmed: bool,
    flagged: bool,
}

fn aggregate(rows: impl Iterator<Item = serde_json::Value>) -> String {
    let mut takes = BTreeMap::<u64, Attempt>::new();
    for row in rows {
        let Some(id) = row["id"].as_u64() else {
            continue;
        };
        let t = takes.entry(id).or_default();
        let data = &row["data"];
        match data["event"].as_str() {
            Some("start") => t.app = data["app"].as_str().map(str::to_owned),
            Some("replay") => {
                t.replay = true;
                t.app = data["app"].as_str().map(str::to_owned);
            }
            Some("method") => t.method = data["method"].as_str().map(str::to_owned),
            Some("result") => t.outcome = serde_json::from_value(data["outcome"].clone()).ok(),
            Some("receipt") => t.confirmed = data["confirmed"] == true,
            Some("feedback") => t.flagged = data["failed"] == true,
            _ => {}
        }
    }
    let mut groups = BTreeMap::<(String, String), [usize; 5]>::new();
    for t in takes.into_values() {
        let Some(app) = t.app else { continue };
        let method = t.method.unwrap_or_else(|| "no_method".into());
        let counts = groups
            .entry((
                app,
                if t.replay {
                    format!("replay:{method}")
                } else {
                    method
                },
            ))
            .or_default();
        let index = match t.outcome {
            Some(Outcome::LocalDraft | Outcome::RawSaved) => continue,
            Some(
                Outcome::NoOutput | Outcome::HexError | Outcome::UsbError | Outcome::Interrupted,
            )
            | None => 4,
            _ if t.flagged => 2,
            Some(Outcome::Inserted) => 0,
            Some(Outcome::Shortcut) if t.confirmed => 0,
            Some(Outcome::Shortcut) => 1,
            Some(Outcome::Recovery) => 3,
        };
        counts[index] += 1;
    }
    let mut out = String::from(
        "App\tMethod\tConfirmed\tUnverified\tFlagged\tDraft\tNo output\tConfirmed/attempted\n",
    );
    for ((app, method), [ok, unknown, failed, draft, no_output]) in groups {
        let n = ok + unknown + failed + draft;
        if n + no_output == 0 {
            continue;
        }
        let pct = if n == 0 {
            "—".into()
        } else {
            format!("{:.1}%", 100. * ok as f64 / n as f64)
        };
        out.push_str(&format!(
            "{app}\t{method}\t{ok}\t{unknown}\t{failed}\t{draft}\t{no_output}\t{pct}\n"
        ));
    }
    out
}

pub fn summary() -> io::Result<String> {
    let root = history::folder()?;
    let dir = root.join("Diagnostics");
    rotate(&dir, history::now(), 0, LIMIT)?;
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("events-") && s.ends_with(".jsonl"))
        {
            files.push(entry.path());
        }
    }
    files.sort();
    let mut text = String::new();
    for file in files {
        text.push_str(&fs::read_to_string(file)?);
        text.push('\n');
    }
    Ok(aggregate(
        text.lines().filter_map(|s| serde_json::from_str(s).ok()),
    ))
}

#[test]
fn replay_feedback_cannot_change_the_original_app() {
    let rows = [
        (
            1,
            Event::Start {
                app: App::from_bundle_name("A"),
                remembered: false,
            },
        ),
        (
            1,
            Event::Result {
                outcome: Outcome::Inserted,
                reason: None,
            },
        ),
        (
            2,
            Event::Replay {
                app: App::from_bundle_name("B"),
                original: 1,
            },
        ),
        (
            2,
            Event::Result {
                outcome: Outcome::Recovery,
                reason: Some("unsupported"),
            },
        ),
        (2, Event::Feedback { failed: true }),
        (2, Event::Feedback { failed: false }),
    ]
    .map(|(id, data)| serde_json::json!({"id":id,"data":data}));
    let flagged = aggregate(rows[..5].iter().cloned());
    assert!(flagged.contains("A\tno_method\t1\t0\t0\t0"));
    assert!(flagged.contains("B\treplay:no_method\t0\t0\t1\t0"));
    let cleared = aggregate(rows.into_iter());
    assert!(cleared.contains("B\treplay:no_method\t0\t0\t0\t1"));
}
#[test]
fn read_alone_is_not_success_and_feedback_overrides_confirmation() {
    let mut rows = Vec::new();
    for id in 1..=4 {
        for data in [
            Event::Start {
                app: App::from_bundle_name("Fixture"),
                remembered: false,
            },
            Event::Audio {
                duration_ms: 1200,
                gaps: 0,
                peak: 1200,
            },
            Event::Hex {
                ms: 30,
                chars: 4,
                error: None,
            },
            Event::Method {
                method: "live",
                caret: true,
            },
            Event::Result {
                outcome: Outcome::Shortcut,
                reason: None,
            },
            Event::Clipboard {
                read_ms: Some(10),
                after_read_ms: Some(500),
                restore: "restored",
            },
            Event::Receipt {
                confirmed: id != 1,
                reason: "fixture",
            },
            Event::Feedback { failed: id >= 3 },
        ] {
            rows.push(serde_json::json!({"id":id,"data":data}));
        }
    }
    rows.push(serde_json::json!({"id":4,"data":Event::Feedback{failed:false}}));
    assert!(aggregate(rows.into_iter()).contains("Fixture\tlive\t2\t1\t1\t0\t0\t50.0%"));
}
