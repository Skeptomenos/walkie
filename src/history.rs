//! Private, bounded recovery store. Entries never contain a live editor handle.
use crate::diagnostics::{self, App, Event, Trace};
use crate::{Phase, State, audio};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 10;
pub const REVIEW: &str = "USB-Lücken · Text prüfen";
const STORAGE: &str = "Verlauf · Speicher prüfen";
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}
pub(crate) fn folder() -> io::Result<PathBuf> {
    let root = std::env::home_dir()
        .ok_or_else(|| io::Error::other("HOME"))?
        .join("Library/Application Support/Walkie/History");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    let info = fs::symlink_metadata(&root)?;
    if !info.is_dir() || info.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::other(STORAGE));
    }
    Ok(root)
}
fn path(root: &Path, id: u64, ext: &str) -> PathBuf {
    root.join(format!("take-{id}.{ext}"))
}
fn create(p: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
}
fn atomic(p: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let tmp = p.with_extension("tmp");
    let mut f = create(&tmp)?;
    let result = write(&mut f)
        .and_then(|_| f.sync_all())
        .and_then(|_| fs::rename(&tmp, p));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

// Keep disk latency off the USB reader. A slow disk may truncate the crash
// checkpoint; the complete in-memory take still replaces it before Hex runs.
pub struct Checkpoint {
    pub id: u64,
    writer: Option<mpsc::SyncSender<Vec<u8>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    offset: usize,
}
impl Checkpoint {
    pub fn discard(self, root: Option<&Path>) {
        let id = self.id;
        drop(self);
        if let Some(dir) = root {
            let _ = remove(&path(dir, id, "part"));
        }
    }
    pub fn start(root: Option<PathBuf>) -> Self {
        let id = now();
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(32);
        let thread = root.and_then(|dir| {
            std::thread::Builder::new()
                .spawn(move || {
                    let Ok(mut f) = create(&path(&dir, id, "part")) else {
                        return;
                    };
                    for block in rx {
                        if f.write_all(&block).is_err() {
                            break;
                        }
                    }
                })
                .ok()
        });
        Self {
            id,
            writer: Some(tx),
            thread,
            offset: 0,
        }
    }
    pub fn push(&mut self, pcm: &[u8], flush: bool) {
        if self.thread.is_none()
            || pcm.len() == self.offset
            || (!flush && pcm.len() - self.offset < 8192)
        {
            return;
        }
        if let Some(tx) = &self.writer {
            if tx.try_send(pcm[self.offset..].to_vec()).is_err() {
                self.writer = None;
            }
            self.offset = pcm.len();
        }
    }
}
impl Drop for Checkpoint {
    fn drop(&mut self) {
        self.writer.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub replay_id: Option<u64>,
    #[serde(default)]
    pub failed_paste: bool,
    #[serde(default)]
    pub review: bool,
    pub id: u64,
    pub target: String,
    pub text: String,
    pub status: String,
    pub error: String,
    pub duration: f64,
    pub peak: u16,
    pub clipped: u64,
    pub gaps: u32,
    pub audio: bool,
    pub trim: u8,
    pub waveform: Vec<u8>,
}
impl Entry {
    pub fn begin_replay(&mut self) -> u64 {
        let id = now().max(self.replay_id.unwrap_or(self.id).saturating_add(1));
        self.replay_id = Some(id);
        self.failed_paste = false;
        id
    }
    #[cfg(not(test))]
    pub fn process(mut take: audio::Take, raw: bool, root: Option<PathBuf>) -> crate::ResultEvent {
        if raw {
            return crate::ResultEvent::Usb(audio::process(take, true));
        }
        let mut entry = std::mem::take(&mut take.history);
        // Damaged audio is usable for review, never for automatic delivery.
        if entry.review {
            take.rejected = None;
            take.gaps.clear();
        }
        entry.status = "Audio gesichert".into();
        let mut saved = root
            .as_ref()
            .is_some_and(|dir| entry.capture(dir, &take.pcm).is_ok());
        let log = Trace::new(root.as_deref(), entry.id);
        if let Some(log) = &log {
            log.record(Event::Audio {
                gaps: entry.gaps,
                peak: entry.peak,
                duration_ms: (entry.duration * 1000.) as u64,
            });
        }
        let started = std::time::Instant::now();
        let done = audio::process(take, false);
        if let audio::Output::Transcript(result) = &done.output {
            if let Some(log) = log {
                log.record(Event::Hex {
                    ms: started.elapsed().as_millis(),
                    chars: result.as_ref().map_or(0, |t| t.chars().count()),
                    error: result.as_ref().err().map(|e| diagnostics::reason(e)),
                });
            }
            match result {
                Ok(text) => {
                    entry.text = text.clone();
                    entry.status = "Einfügen ungeklärt".into();
                }
                Err(e) => {
                    entry.error = e.clone();
                    entry.status = "Nicht transkribiert".into();
                }
            }
        }
        if let Some(dir) = root {
            saved &= entry.save(&dir).is_ok();
        }
        crate::ResultEvent::Archived(entry, done, saved)
    }
    pub fn time(&self) -> String {
        let seconds = (self.id / 1_000_000) as libc::time_t;
        let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: localtime_r initializes the supplied tm only on success.
        unsafe {
            if libc::localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
                return "--:--".into();
            }
            let t = tm.assume_init();
            format!(
                "{:02}.{:02}.  {:02}:{:02}:{:02}",
                t.tm_mday,
                t.tm_mon + 1,
                t.tm_hour,
                t.tm_min,
                t.tm_sec
            )
        }
    }
    pub fn length(&self) -> String {
        let s = self.duration.round() as u64;
        format!("{:02}:{:02}", s / 60, s % 60)
    }
    fn save(&self, dir: &Path) -> io::Result<()> {
        atomic(&path(dir, self.id, "json"), |f| {
            Ok(serde_json::to_writer(f, self)?)
        })
    }
    fn capture(&mut self, dir: &Path, pcm: &[u8]) -> io::Result<()> {
        self.duration = pcm.len() as f64 / 112500.;
        let size = (pcm.len() / 2).div_ceil(64).max(1) * 2;
        self.waveform = pcm
            .chunks(size)
            .map(|c| {
                c.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() / 128)
                    .max()
                    .unwrap_or(0)
                    .min(255) as u8
            })
            .collect();
        if self.peak == 0 {
            self.peak = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b).unsigned_abs())
                .max()
                .unwrap_or(0);
        }
        atomic(&path(dir, self.id, "wav"), |f| {
            f.write_all(&audio::file_header(pcm.len() as u64))?;
            f.write_all(pcm)
        })?;
        self.audio = true;
        self.save(dir)?;
        remove(&path(dir, self.id, "part"))
    }
}
fn remove(p: &Path) -> io::Result<()> {
    match fs::remove_file(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
fn erase(dir: &Path, id: u64) -> io::Result<()> {
    for ext in ["part", "wav", "json"] {
        remove(&path(dir, id, ext))?
    }
    Ok(())
}
fn restore(dir: &Path, days: u64) -> io::Result<Vec<Entry>> {
    let mut ids = std::collections::BTreeSet::new();
    for f in fs::read_dir(dir)? {
        let f = f?;
        if !f.file_type()?.is_file() {
            continue;
        }
        let name = f.file_name();
        let Some((id, ext)) = name
            .to_str()
            .and_then(|s| s.strip_prefix("take-"))
            .and_then(|s| s.split_once('.'))
        else {
            continue;
        };
        let Ok(id) = id.parse::<u64>() else { continue };
        match ext {
            "tmp" => remove(&f.path())?,
            "json" | "part" | "wav" => {
                ids.insert(id);
            }
            _ => {}
        }
    }
    let mut entries = Vec::new();
    for id in ids.into_iter().rev() {
        let wav = path(dir, id, "wav");
        let part = path(dir, id, "part");
        let metadata = path(dir, id, "json");
        if !metadata.exists() && !wav.exists() && fs::metadata(&part)?.len() < 2 {
            remove(&part)?;
            continue;
        }
        if entries.len() >= LIMIT || (days != 0 && now().saturating_sub(id) > days * 86_400_000_000)
        {
            erase(dir, id)?;
            continue;
        }
        let mut e = fs::read(&metadata)
            .ok()
            .and_then(|b| serde_json::from_slice::<Entry>(&b).ok())
            .filter(|e| e.id == id)
            .unwrap_or_else(|| Entry {
                id,
                status: "Unterbrochen".into(),
                target: "EP-2350".into(),
                ..Default::default()
            });
        if !wav.exists() && part.exists() {
            let mut pcm = fs::read(&part)?;
            pcm.truncate(pcm.len() & !1);
            e.capture(dir, &pcm)?;
        } else if wav.exists() {
            remove(&part)?;
            e.audio = true;
            if e.duration == 0. {
                e.duration = fs::metadata(&wav)?.len().saturating_sub(44) as f64 / 112500.;
            }
        } else {
            e.audio = false;
        }
        entries.push(e);
    }
    Ok(entries)
}

#[derive(Default)]
pub struct History {
    pub root: Option<PathBuf>,
    pub rows: Vec<Entry>,
    pub selected: usize,
    pub days: u64,
    pub note: String,
    pub confirm: Option<u64>,
    pub playing: Option<std::process::Child>,
    pub active: Option<Entry>,
    pub retry: Option<mpsc::Receiver<(u64, Result<String, String>)>>,
    pub retention: Option<u64>,
    pub hex_started: Option<std::time::Instant>,
    pub hex_duration: f64,
    pub next_expiry: Option<std::time::Instant>,
}
impl History {
    pub fn open(&mut self) {
        match folder() {
            Ok(dir) => {
                let _ = remove(&dir.join("days.tmp"));
                self.days = fs::read_to_string(dir.join("days"))
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| matches!(n, 1 | 7 | 30))
                    .unwrap_or(0);
                diagnostics::prune(&dir);
                self.root = Some(dir);
                self.reload();
            }
            Err(_) => self.note = STORAGE.into(),
        }
    }
    pub fn reload(&mut self) {
        let Some(dir) = &self.root else { return };
        match restore(dir, self.days) {
            Ok(rows) => {
                self.rows = rows;
                self.selected = 0;
                self.confirm = None;
            }
            Err(_) => self.note = STORAGE.into(),
        }
    }
    pub fn stop(&mut self) {
        if let Some(mut child) = self.playing.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    pub fn select(&mut self, i: usize) {
        self.stop();
        self.confirm = None;
        self.retention = None;
        self.selected = i;
        self.note.clear();
    }
    pub fn commit(&mut self, e: Entry) {
        if let Some(dir) = &self.root {
            if e.save(dir).is_err() {
                self.note = STORAGE.into();
                return;
            }
            self.reload();
            self.selected = self.rows.iter().position(|row| row.id == e.id).unwrap_or(0);
        }
    }
    pub fn finish(&mut self, status: &str, error: &str) {
        if let Some(mut entry) = self.active.take() {
            entry.status = status.into();
            entry.error = if error.is_empty() && entry.review {
                REVIEW.into()
            } else {
                error.into()
            };
            self.commit(entry);
        }
    }
    pub fn native(&mut self, result: &Result<String, String>) {
        let duration = std::mem::take(&mut self.hex_duration);
        if self.root.is_none() {
            return;
        }
        let mut entry = Entry {
            id: now(),
            target: "Walkie · Hex".into(),
            duration,
            ..Default::default()
        };
        match result {
            Ok(text) if !text.trim().is_empty() => {
                entry.text = text.clone();
                entry.status = "Lokal".into();
            }
            _ => {
                entry.status = "Nicht transkribiert".into();
                entry.error = result
                    .as_ref()
                    .err()
                    .cloned()
                    .unwrap_or_else(|| "Keine Sprache erkannt".into());
            }
        }
        if let Some(log) = Trace::new(self.root.as_deref(), entry.id) {
            log.record(Event::Start {
                app: App::from_bundle_name("Hex"),
                remembered: false,
            });
            log.record(Event::Native {
                duration_ms: (duration * 1000.) as u64,
            });
            log.record(Event::Result {
                outcome: if entry.text.is_empty() {
                    diagnostics::Outcome::HexError
                } else {
                    diagnostics::Outcome::LocalDraft
                },
                reason: (!entry.error.is_empty()).then(|| diagnostics::reason(&entry.error)),
            });
        }
        self.commit(entry);
    }
    fn wav(&self, e: &Entry) -> Option<PathBuf> {
        Some(path(self.root.as_ref()?, e.id, "wav"))
    }
    fn play(&mut self, e: &Entry) -> io::Result<()> {
        if self.playing.is_some() {
            self.stop();
            return Ok(());
        }
        let file = self.wav(e).ok_or_else(|| io::Error::other(STORAGE))?;
        self.playing = Some(
            std::process::Command::new("/usr/bin/afplay")
                .arg(file)
                .spawn()?,
        );
        Ok(())
    }
    fn transcribe(&mut self, e: &Entry) {
        let Some(file) = self.wav(e) else { return };
        self.stop();
        self.note = "Hex verarbeitet".into();
        let (tx, rx) = mpsc::channel();
        self.retry = Some(rx);
        let (id, trim) = (e.id, e.trim);
        std::thread::spawn(move || {
            let result = read_audio(&file)
                .map_err(|_| STORAGE.to_owned())
                .and_then(|pcm| audio::dictate(&pcm, trim, None));
            let _ = tx.send((id, result));
        });
    }
    fn delete(&mut self, id: u64) -> io::Result<()> {
        if self.confirm != Some(id) {
            self.confirm = Some(id);
            return Ok(());
        }
        if let Some(dir) = &self.root {
            erase(dir, id)?;
        }
        self.rows.retain(|e| e.id != id);
        self.select(self.selected.min(self.rows.len().saturating_sub(1)));
        Ok(())
    }
    fn apply_days(&mut self, days: u64) -> io::Result<()> {
        if !matches!(days, 0 | 1 | 7 | 30) {
            return Err(io::Error::other("Invalid retention"));
        }
        if let Some(dir) = &self.root {
            atomic(&dir.join("days"), |f| write!(f, "{days}"))?;
        }
        self.days = days;
        self.retention = None;
        self.reload();
        Ok(())
    }
    pub fn poll(&mut self, tx: &mut rune::Tx, idle: bool) -> bool {
        let mut changed = false;
        if idle
            && self.days != 0
            && self.root.is_some()
            && self
                .next_expiry
                .is_none_or(|t| t <= std::time::Instant::now())
        {
            self.next_expiry = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
            if self
                .rows
                .last()
                .is_some_and(|e| now().saturating_sub(e.id) > self.days * 86_400_000_000)
            {
                self.stop();
                self.reload();
                changed = true;
            }
        }
        if let Some(c) = &mut self.playing {
            match c.try_wait() {
                Ok(None) => tx.wake_after(std::time::Duration::from_millis(120)),
                status => {
                    if !matches!(status,Ok(Some(s)) if s.success()) {
                        self.note = "Wiedergabe fehlgeschlagen".into();
                    }
                    self.playing = None;
                    changed = true;
                }
            }
        }
        if let Some(rx) = &self.retry {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    tx.wake_after(std::time::Duration::from_millis(60));
                    return changed;
                }
                Err(_) => self.note = "Vorgang unterbrochen".into(),
                Ok((id, result)) => {
                    if let Some(log) = Trace::new(self.root.as_deref(), id) {
                        log.record(Event::Retry {
                            ok: result.as_ref().is_ok_and(|s| !s.trim().is_empty()),
                        });
                    }
                    if let Some(mut e) = self.rows.iter().find(|e| e.id == id).cloned() {
                        match result {
                            Ok(text) if !text.trim().is_empty() => {
                                e.text = text;
                                e.error.clear();
                                e.status = "Neu transkribiert".into();
                                self.note = "Neu transkribiert".into();
                            }
                            other => {
                                e.error = other
                                    .err()
                                    .unwrap_or_else(|| "Keine Sprache erkannt".into());
                                self.note = e.error.clone();
                            }
                        }
                        self.commit(e);
                    }
                }
            }
            self.retry = None;
            changed = true;
        }
        changed
    }
    pub fn demo() -> Self {
        let mut h = Self::default();
        for i in 0..10 {
            let (target, status, text) = match i % 3 {
                0 => (
                    "T3 Code",
                    "Entwurf",
                    "Bitte prüfe die Aufnahme noch einmal. Die drei roten LEDs sollen direkt nach dem Loslassen aufleuchten und bis zum Ende der Verarbeitung sichtbar bleiben.",
                ),
                1 => (
                    "OpenCode",
                    "Eingefügt",
                    "Füge einen Test für den Fokuswechsel hinzu.",
                ),
                _ => (
                    "Walkie",
                    "Lokal",
                    "Morgen die neuen Einstellungen am Mikrofon testen.",
                ),
            };
            h.rows.push(Entry {
                id: now() - i * 183_000_000,
                target: target.into(),
                text: text.into(),
                status: status.into(),
                duration: 18. + i as f64,
                peak: 6340,
                audio: true,
                gaps: u32::from(i % 3 == 0),
                error: if i % 3 == 0 {
                    "Textfeld oder Cursor gewechselt".into()
                } else {
                    String::new()
                },
                waveform: (0..64).map(|k| ((k * 19) % 47) as u8).collect(),
                ..Default::default()
            });
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "walkie-history-{}-{}",
                std::process::id(),
                now()
            ));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }
        fn reopen(&self) -> History {
            let mut h = History::default();
            h.root = Some(self.0.clone());
            h.reload();
            h
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn replay_feedback_survives_restart_without_flagging_the_original() {
        let sandbox = Sandbox::new();
        let mut state = State {
            history: sandbox.reopen(),
            ..Default::default()
        };
        let mut entry = Entry {
            id: now(),
            text: "fixture".into(),
            status: "Eingefügt".into(),
            failed_paste: true,
            ..Default::default()
        };
        let original = entry.id;
        let attempt = entry.begin_replay();
        assert_ne!(original, attempt);
        assert!(!entry.failed_paste);
        state.history.commit(entry);
        for expected in [true, false] {
            state.history_action(Action::Feedback);
            state.history = sandbox.reopen();
            assert_eq!(state.history.rows[0].failed_paste, expected);
        }
        let file = fs::read_dir(sandbox.0.join("Diagnostics"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let events = fs::read_to_string(file).unwrap();
        assert_eq!(events.lines().count(), 2);
        for row in events.lines() {
            let row: serde_json::Value = serde_json::from_str(row).unwrap();
            assert_eq!(row["id"], attempt);
        }
        state.history_action(Action::Delete);
        state.history_action(Action::Delete);
        assert!(sandbox.reopen().rows.is_empty());
        assert!(sandbox.0.join("Diagnostics").is_dir());
    }
    #[test]
    fn native_failure_leaves_only_classified_diagnostics() {
        let sandbox = Sandbox::new();
        let mut h = sandbox.reopen();
        h.native(&Err("secret https://example.invalid".into()));
        let dir = sandbox.0.join("Diagnostics");
        assert!(dir.is_dir(), "no persistent diagnostics");
        let file = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
        let log = fs::read_to_string(file).unwrap();
        assert!(log.contains("hex_error"));
        assert!(!log.contains("secret"));
        assert!(!log.contains("https"));
    }
    #[test]
    fn damaged_audio_is_never_passed_to_hex() {
        let root = Sandbox::new();
        let file = path(&root.0, 1, "wav");
        for bytes in [vec![0; 64], audio::file_header(0), audio::file_header(200)] {
            fs::write(&file, bytes).unwrap();
            assert!(read_audio(&file).is_err());
        }
    }
    #[test]
    fn hundred_takes_leave_ten_private_pairs_after_restart() {
        let root = Sandbox::new();
        let mut h = root.reopen();
        for id in 1..=100 {
            let mut entry = Entry {
                id,
                text: format!("fixture {id}"),
                ..Default::default()
            };
            entry.capture(&root.0, &[id as u8; 2048]).unwrap();
            h.commit(entry);
            assert!(h.rows.len() <= 10);
        }
        drop(h);
        let h = root.reopen();
        assert_eq!(h.rows.len(), 10);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 20);
        for (i, e) in h.rows.iter().enumerate() {
            assert_eq!(e.id, 100 - i as u64);
            assert_eq!(e.text, format!("fixture {}", e.id));
            assert_eq!(
                read_audio(&h.wav(e).unwrap()).unwrap(),
                vec![e.id as u8; 2048]
            );
            for ext in ["wav", "json"] {
                assert_eq!(
                    fs::metadata(path(&root.0, e.id, ext))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
        }
    }
    #[test]
    fn crash_before_hex_restores_partial_audio_without_submission() {
        let root = Sandbox::new();
        let mut checkpoint = Checkpoint::start(Some(root.0.clone()));
        let pcm = vec![23; 8192];
        checkpoint.push(&pcm, false);
        let id = checkpoint.id;
        drop(checkpoint);
        let h = root.reopen();
        let e = &h.rows[0];
        assert_eq!(e.id, id);
        assert_eq!(e.status, "Unterbrochen");
        assert!(e.text.is_empty() && e.audio);
        assert_eq!(read_audio(&h.wav(e).unwrap()).unwrap(), pcm);
        assert!(!path(&root.0, id, "part").exists());
        let mut discarded = Checkpoint::start(Some(root.0.clone()));
        discarded.push(&pcm, true);
        discarded.discard(Some(&root.0));
        assert_eq!(root.reopen().rows.len(), 1);
    }
    #[test]
    fn manual_delete_needs_confirmation_and_expiry_only_removes_old_takes() {
        let root = Sandbox::new();
        let mut h = root.reopen();
        let current = now();
        for id in [current - 2 * 86_400_000_000, current] {
            h.commit(Entry {
                id,
                ..Default::default()
            });
        }
        fs::write(root.0.join("other.wav"), b"keep").unwrap();
        h.apply_days(1).unwrap();
        assert_eq!(h.rows.len(), 1);
        h.delete(current).unwrap();
        assert_eq!(root.reopen().rows.len(), 1);
        h.delete(current).unwrap();
        assert!(root.reopen().rows.is_empty());
        assert_eq!(fs::read(root.0.join("other.wav")).unwrap(), b"keep");
    }
    #[test]
    fn failed_retry_preserves_prior_text_and_offline_queue_across_restart() {
        let root = Sandbox::new();
        let mut e = Entry {
            id: now(),
            text: "Original".into(),
            status: "Einfügen ungeklärt".into(),
            ..Default::default()
        };
        e.capture(&root.0, &[42; 1024]).unwrap();
        for result in [Err("Bitte Hex starten".into()), Ok("Neu 🎤".into())] {
            let (tx, rx) = mpsc::channel();
            let mut h = root.reopen();
            h.retry = Some(rx);
            tx.send((e.id, result.clone())).unwrap();
            assert!(h.poll(&mut rune::Tx::default(), false));
            let saved = &root.reopen().rows[0];
            assert_eq!(
                saved.text,
                result.clone().unwrap_or_else(|_| "Original".into())
            );
            assert_eq!(saved.error, result.err().unwrap_or_default());
            assert_eq!(read_audio(&h.wav(saved).unwrap()).unwrap(), [42; 1024]);
        }
    }
}
impl Drop for History {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_audio(file: &Path) -> io::Result<Vec<u8>> {
    let mut f = File::open(file)?;
    let total = f.metadata()?.len();
    let header =
        audio::file_header(total.saturating_sub(if total > u32::MAX as u64 + 8 { 80 } else { 44 }));
    let mut prefix = vec![0; header.len()];
    f.read_exact(&mut prefix)?;
    if prefix != header || total <= header.len() as u64 || !total.is_multiple_of(2) {
        return Err(io::Error::other("Invalid Walkie WAV"));
    }
    let mut pcm = Vec::new();
    f.read_to_end(&mut pcm)?;
    Ok(pcm)
}

#[derive(Clone, Copy)]
pub enum Action {
    Feedback,
    Play,
    Retry,
    Insert,
    Delete,
    Days(u64),
    Apply,
    Cancel,
}
impl State {
    pub fn history_busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Draft(..))
            || self.history.retry.is_some()
            || self.background.replaying()
    }
    pub fn history_action(&mut self, action: Action) {
        if self.history_busy() {
            return;
        }
        let h = &mut self.history;
        h.note.clear();
        if !matches!(action, Action::Delete) {
            h.confirm = None
        }
        if !matches!(action, Action::Play) {
            h.stop()
        }
        match action {
            Action::Days(days) => {
                h.retention = Some(days);
                return;
            }
            Action::Apply => {
                if let Some(days) = h.retention
                    && h.apply_days(days).is_err()
                {
                    h.note = STORAGE.into();
                }
                return;
            }
            Action::Cancel => {
                h.retention = None;
                return;
            }
            _ => h.retention = None,
        }
        let Some(e) = h.rows.get(h.selected).cloned() else {
            return;
        };
        match action {
            Action::Feedback if !e.text.is_empty() => {
                let mut e = e;
                e.failed_paste = !e.failed_paste;
                if let Some(log) = Trace::new(h.root.as_deref(), e.replay_id.unwrap_or(e.id))
                    && log
                        .write(Event::Feedback {
                            failed: e.failed_paste,
                        })
                        .is_ok()
                {
                    h.commit(e);
                } else {
                    h.note = STORAGE.into();
                }
            }
            Action::Play if e.audio => {
                if h.play(&e).is_err() {
                    h.note = "Wiedergabe fehlgeschlagen".into()
                }
            }
            Action::Retry if e.audio => {
                self.standby = None;
                h.transcribe(&e);
            }
            Action::Insert if !e.text.is_empty() => {
                if self.background.replay_label().is_none() {
                    h.note = "Kein Ziel · Erst Textfeld wählen".into();
                    return;
                }
                if let Err(reason) = self.background.replay(e.id) {
                    h.note = reason.into();
                } else {
                    self.standby = None;
                    h.note = "Einfügen …".into();
                }
            }
            Action::Delete if h.delete(e.id).is_err() => h.note = STORAGE.into(),
            _ => {}
        }
    }
}
