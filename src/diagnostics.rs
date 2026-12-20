//! Local operational evidence. No transcript, free-form error, or AX value
//! crosses the event boundary. Clipboard reads are not delivery receipts.
use crate::{focus, history};
use serde::Serialize;
mod report;
pub use report::summary;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const DAY: u64 = 86_400_000_000;
const LIMIT: u64 = 20_000_000;

#[derive(Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Inserted,
    Shortcut,
    Recovery,
    LocalDraft,
    NoOutput,
    UsbError,
    HexError,
    Interrupted,
    RawSaved,
}
impl Outcome {
    pub fn debug_name(self) -> &'static str {
        match self {
            Self::Inserted => "inserted",
            Self::Shortcut => "shortcut",
            Self::Recovery => "recovery",
            Self::LocalDraft => "local_draft",
            Self::NoOutput => "no_output",
            Self::UsbError => "usb_error",
            Self::HexError => "hex_error",
            Self::Interrupted => "interrupted",
            Self::RawSaved => "raw_saved",
        }
    }
}

#[derive(Clone)]
pub struct Trace {
    dir: PathBuf,
    id: u64,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Native {
        duration_ms: u64,
    },
    Start {
        app: App,
        remembered: bool,
    },
    Audio {
        gaps: u32,
        peak: u16,
        duration_ms: u64,
    },
    Hex {
        ms: u128,
        chars: usize,
        error: Option<&'static str>,
    },
    Blocked {
        stage: &'static str,
        reason: &'static str,
        ax: Option<&'static str>,
    },
    Method {
        method: &'static str,
        caret: bool,
    },
    Result {
        outcome: Outcome,
        reason: Option<&'static str>,
    },
    Clipboard {
        read_ms: Option<u128>,
        after_read_ms: Option<u128>,
        restore: &'static str,
    },
    Dispatched {
        live: bool,
    },
    Receipt {
        confirmed: bool,
        reason: &'static str,
    },
    Feedback {
        failed: bool,
    },
    Replay {
        app: App,
        original: u64,
    },
    Retry {
        ok: bool,
    },
}

#[derive(Serialize)]
pub struct App(String);
impl App {
    pub fn from_bundle_name(name: &str) -> Self {
        Self(
            if !name.is_empty()
                && name.len() <= 64
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            {
                name.into()
            } else {
                "unknown".into()
            },
        )
    }
}

pub fn reason(error: &str) -> &'static str {
    match error {
        focus::PERMISSION => "permission",
        focus::CHANGED => "target_changed",
        focus::UNSUPPORTED => "unsupported",
        focus::UNCONFIRMED => "unconfirmed",
        focus::NOT_EMPTY => "nonempty",
        crate::paste::BUSY => "clipboard_busy",
        history::REVIEW => "review",
        s if s.starts_with("Keine Sprache") => "no_speech",
        s if s.starts_with("USB-Aussetzer") => "usb_gap",
        s if s.starts_with("Zu kurz") || s.starts_with("Kein USB-Ton") => "silent",
        _ => "other",
    }
}

impl Trace {
    pub fn new(root: Option<&Path>, id: u64) -> Option<Self> {
        Some(Self {
            dir: root?.join("Diagnostics"),
            id,
        })
    }
    pub fn record(&self, event: Event) {
        if self.write(event).is_err() {
            eprintln!("Walkie: local diagnostics unavailable");
        }
    }
    pub fn write(&self, event: Event) -> io::Result<()> {
        let now = history::now();
        let mut line = serde_json::to_vec(
            &serde_json::json!({"v":1,"version":env!("CARGO_PKG_VERSION"),"id":self.id,"unix_us":now,"elapsed_ms":now.saturating_sub(self.id)/1000,"data":event}),
        )?;
        line.push(b'\n');
        let path = rotate(&self.dir, now, line.len() as u64, LIMIT)?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?
            .write_all(&line)
    }
}

// UTC day buckets. Drop whole old buckets before exceeding either limit.
fn rotate(dir: &Path, now: u64, incoming: u64, limit: u64) -> io::Result<PathBuf> {
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let m = fs::symlink_metadata(dir)?;
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::other("private directory required"));
    }
    let today = now / DAY;
    let mut files = Vec::new();
    let mut total = incoming;
    for item in fs::read_dir(dir)? {
        let item = item?;
        let Some(day) = item.file_name().to_str().and_then(|n| {
            n.strip_prefix("events-")?
                .strip_suffix(".jsonl")?
                .parse::<u64>()
                .ok()
        }) else {
            continue;
        };
        if !item.file_type()?.is_file() {
            return Err(io::Error::other("invalid log"));
        }
        let size = item.metadata()?.len();
        if today.saturating_sub(day) >= 30 {
            fs::remove_file(item.path())?;
        } else {
            total += size;
            files.push((day, size, item.path()));
        }
    }
    files.sort_unstable();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        fs::remove_file(path)?;
        total -= size;
    }
    Ok(dir.join(format!("events-{today}.jsonl")))
}

pub fn prune(root: &Path) {
    if rotate(&root.join("Diagnostics"), history::now(), 0, LIMIT).is_err() {
        eprintln!("Walkie: cannot rotate diagnostics");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_bounds_age_and_size_without_touching_other_files() {
        let dir = std::env::temp_dir().join(format!("walkie-log-{}", history::now()));
        for day in [1, 2, 30] {
            fs::write(rotate(&dir, day * DAY, 3, 10).unwrap(), b"123").unwrap();
        }
        fs::write(dir.join("keep"), b"keep").unwrap();
        rotate(&dir, 31 * DAY, 0, 10).unwrap();
        assert!(!dir.join("events-1.jsonl").exists());
        assert!(dir.join("events-2.jsonl").exists());
        rotate(&dir, 31 * DAY, 5, 10).unwrap();
        assert!(!dir.join("events-2.jsonl").exists());
        assert!(dir.join("events-30.jsonl").exists());
        assert!(dir.join("keep").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
