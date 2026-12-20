use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HEX: &str = "/opt/homebrew/bin/hex";
pub mod lab;

#[derive(Default)]
pub(crate) struct Take {
    pub history: Box<crate::history::Entry>,
    pub trim: u8,
    pub pcm: Vec<u8>,
    pub gaps: Vec<(u64, u64, u32)>,
    pub metadata: Option<serde_json::Value>,
    pub rejected: Option<&'static str>,
}

fn save(
    root: &std::path::Path,
    pcm: &[u8],
    metadata: Option<&serde_json::Value>,
) -> std::io::Result<std::path::PathBuf> {
    use std::{
        fs,
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    let info = fs::symlink_metadata(root)?;
    if !info.is_dir() || info.permissions().mode() & 0o077 != 0 {
        return Err(std::io::Error::other("Private folder required"));
    }
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = root.join(format!("walkie-{id}.wav"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options.open(&path)?;
    file.write_all(&file_header(pcm.len() as u64))?;
    file.write_all(pcm)?;
    if let Some(data) = metadata {
        let json = options.open(path.with_extension("json"))?;
        serde_json::to_writer_pretty(json, data)?;
    }
    Ok(path)
}

pub enum Output {
    Raw(Result<std::path::PathBuf, String>, Option<&'static str>),
    Transcript(Result<String, String>),
}

pub struct Completed {
    pub led_log: Option<std::fs::File>,
    pub output: Output,
    pub debug_failed: bool,
}

fn hex_pcm<'a>(original: &'a [u8], gaps: &[(u64, u64, u32)]) -> std::borrow::Cow<'a, [u8]> {
    if gaps.is_empty() {
        return std::borrow::Cow::Borrowed(original);
    }
    let mut pcm = Vec::with_capacity(original.len() + gaps.len() * 1024);
    let mut start = 0;
    for &(offset, blocks, _) in gaps {
        let end = offset as usize * 2;
        pcm.extend_from_slice(&original[start..end]);
        pcm.resize(pcm.len() + blocks as usize * 64, 0);
        start = end;
    }
    pcm.extend_from_slice(&original[start..]);
    std::borrow::Cow::Owned(pcm)
}

#[test]
fn two_ring_gaps_only_pad_hex_input() {
    let take = Take {
        pcm: vec![1, 2, 3, 4, 5, 6],
        gaps: vec![(1, 16, 9671), (2, 16, 9671)],
        ..Default::default()
    };
    let padded = hex_pcm(&take.pcm, &take.gaps);
    assert_eq!(
        &*padded,
        [&[1, 2][..], &[0; 1024], &[3, 4], &[0; 1024], &[5, 6]].concat()
    );
    assert_eq!(take.pcm, [1, 2, 3, 4, 5, 6]);
}

pub fn process(mut take: Take, raw: bool) -> Completed {
    let start = Instant::now();
    let result = if raw {
        None
    } else {
        Some(match take.rejected {
            Some(e) => Err(e.to_owned()),
            None => dictate(
                &hex_pcm(&take.pcm, &take.gaps),
                take.trim,
                take.metadata.as_mut(),
            ),
        })
    };
    if let Some(data) = take.metadata.as_mut() {
        data["raw"] = raw.into();
        data["walkie_version"] = env!("CARGO_PKG_VERSION").into();
        data["hex_invoked"] = (!raw && take.rejected.is_none()).into();
        data["processing_ms"] = serde_json::json!(start.elapsed().as_millis());
        data["hex_result"] = match &result {
            Some(Ok(text)) => serde_json::json!({"text":text}),
            Some(Err(error)) => serde_json::json!({"error":error}),
            None => serde_json::Value::Null,
        };
        if !raw
            && take.rejected.is_none()
            && let Ok(status) = crate::process::run(Command::new(HEX).arg("status"), 2)
        {
            let text = String::from_utf8_lossy(&status.stdout);
            data["hex_model"] = serde_json::json!(
                text.lines()
                    .find_map(|s| s.strip_prefix("Model"))
                    .map(str::trim)
            );
            data["hex_version"] = serde_json::json!(text.split_whitespace().nth(1));
        }
    }
    let saved = if raw || take.metadata.is_some() {
        std::env::home_dir().and_then(|home| {
            save(
                &home.join(if raw {
                    "Library/Application Support/Walkie/Raw"
                } else {
                    "Library/Application Support/Walkie/Debug"
                }),
                &take.pcm,
                take.metadata.as_ref(),
            )
            .ok()
        })
    } else {
        None
    };
    let led_log = saved
        .as_ref()
        .filter(|_| take.metadata.is_some())
        .and_then(|path| {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path.with_extension("events.jsonl"))
                .ok()
        });
    Completed {
        debug_failed: take.metadata.is_some() && led_log.is_none(),
        led_log,
        output: match result {
            None => Output::Raw(
                saved.ok_or_else(|| "WAV konnte nicht gespeichert werden".into()),
                take.rejected,
            ),
            Some(text) => Output::Transcript(text),
        },
    }
}

// A RIFF length is only 32 bits. Use RF64 for long RAW and debug exports.
pub(crate) fn file_header(bytes: u64) -> Vec<u8> {
    if bytes <= u64::from(u32::MAX) - 36 {
        return wav_header(bytes as u32);
    }
    let mut h = b"RF64\xff\xff\xff\xffWAVEds64".to_vec();
    h.extend(28u32.to_le_bytes());
    h.extend((bytes + 72).to_le_bytes());
    h.extend(bytes.to_le_bytes());
    h.extend((bytes / 2).to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(&wav_header(0)[12..40]);
    h.extend(u32::MAX.to_le_bytes());
    h
}

fn wav_header(bytes: u32) -> Vec<u8> {
    let rate = crate::usb_meter::RATE;
    let mut h = b"RIFF".to_vec();
    h.extend((36 + bytes).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend([1, 0, 1, 0]);
    h.extend(rate.to_le_bytes());
    h.extend((rate * 2).to_le_bytes());
    h.extend([2, 0, 16, 0]);
    h.extend(b"data");
    h.extend(bytes.to_le_bytes());
    h
}

fn no_speech(trim: u8) -> String {
    let tip = match trim {
        0..=69 => "Versuch 70 %.",
        70..=74 => "Versuch 75 %.",
        _ => "Sprich näher ins Mikro.",
    };
    format!("Keine Sprache erkannt · Regler {trim} %\n{tip}")
}

fn with_retry(
    pcm: &[u8],
    trim: u8,
    started: Instant,
    passes: usize,
    mut debug: Option<&mut serde_json::Value>,
    mut transcribe: impl FnMut(&[u8]) -> Result<Option<String>, String>,
) -> Result<String, String> {
    let mut gain = 1.0_f64;
    let mut boosted = Vec::new();
    let mut ceiling = None;
    for (pass, key) in ["hex_original", "hex_retry", "hex_retry_2", "hex_retry_3"]
        .into_iter()
        .take(passes)
        .enumerate()
    {
        if pass > 0 {
            let samples = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b));
            let limit = *ceiling.get_or_insert_with(|| {
                let peak = samples.clone().map(i16::unsigned_abs).max().unwrap_or(0);
                if peak == 0 {
                    1.
                } else {
                    26028. / f64::from(peak)
                } // -2 dBFS
            });
            let next = match pass {
                1 => 10_f64.powf(9. / 20.).min(limit),
                2 => 10_f64.powf(15. / 20.).min(limit),
                _ => limit,
            };
            if next <= gain {
                break;
            }
            gain = next;
            boosted.clear();
            boosted.reserve(pcm.len());
            for sample in samples {
                boosted.extend(((f64::from(sample) * gain).round() as i16).to_le_bytes());
            }
        }
        let start = if pass == 0 { started } else { Instant::now() };
        let outcome = transcribe(if pass == 0 { pcm } else { &boosted });
        if let Some(data) = debug.as_deref_mut() {
            data[key] = serde_json::json!({
                "gain_db": 20. * gain.log10(),
                "elapsed_ms": start.elapsed().as_millis(),
                "text": outcome.as_ref().ok().and_then(|v|v.as_deref()),
                "error": match &outcome {
                    Ok(None) => Some("Keine Sprache erkannt"),
                    Err(e) => Some(e.as_str()),
                    Ok(Some(_)) => None,
                }
            });
        }
        if let Some(text) = outcome? {
            return Ok(text);
        }
    }
    Err(no_speech(trim))
}

struct Bridge {
    child: Child,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Bridge {
    fn start() -> Option<Self> {
        let script = std::env::current_exe()
            .ok()?
            .parent()?
            .parent()?
            .join("Resources/hex/transcribe.mjs");
        #[cfg(debug_assertions)]
        let script = if script.is_file() {
            script
        } else {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("macos/hex/transcribe.mjs")
        };
        if !script.is_file() {
            return None;
        }
        let child = Command::new("/opt/homebrew/bin/node")
            .env_clear()
            .current_dir("/")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self { child })
    }
    fn run(&mut self, pcm: &[u8]) -> Option<String> {
        use std::io::{BufRead, Read, Write};
        let mut input = self.child.stdin.take()?;
        let mut output = self.child.stdout.take()?;
        let pcm = pcm.to_vec();
        let (input, output, line) =
            crate::process::bounded(&mut self.child, Duration::from_secs(22), move || {
                input.write_all(&wav_header(pcm.len() as u32))?;
                input.write_all(&pcm)?;
                let mut line = String::new();
                std::io::BufReader::new((&mut output).take(1024 * 1024)).read_line(&mut line)?;
                if !line.ends_with('\n') {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                Ok((input, output, line))
            })
            .ok()?;
        self.child.stdin = Some(input);
        self.child.stdout = Some(output);
        let reply: serde_json::Value = serde_json::from_str(&line).ok()?;
        Some(reply["transcript"].as_str()?.trim().to_owned())
    }
}

// A lost response may have reached Hex. Charge it against the retry limit.
fn direct(pcm: &[u8]) -> Result<Option<String>, ()> {
    if pcm.len() > HEX_BYTES {
        let mut parts = Vec::new();
        for part in segments(pcm) {
            let Some(text) = direct(part)? else {
                return Ok(None);
            };
            if !text.is_empty() {
                parts.push(text);
            }
        }
        return Ok(Some(parts.join(" ")));
    }
    static BRIDGE: std::sync::Mutex<Option<Bridge>> = std::sync::Mutex::new(None);
    let mut slot = BRIDGE.lock().map_err(|_| ())?;
    if slot.is_none() {
        *slot = Bridge::start();
    }
    let Some(bridge) = slot.as_mut() else {
        return Ok(None);
    };
    let reply = bridge.run(pcm);
    if reply.is_none() {
        *slot = None;
    }
    reply.map(Some).ok_or(())
}

const SECOND: usize = crate::usb_meter::RATE as usize * 2;
const HEX_BYTES: usize = 60 * SECOND;

// Keep the helper's bounded frame size. Split between samples in the quietest
// 80 ms of a ten-second search window; never discard or duplicate PCM.
fn segments(mut pcm: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        if pcm.is_empty() {
            return None;
        }
        let cut = if pcm.len() <= HEX_BYTES {
            pcm.len()
        } else {
            let window = SECOND * 8 / 100;
            let quiet = pcm[45 * SECOND..55 * SECOND]
                .chunks_exact(window)
                .enumerate()
                .min_by_key(|(_, chunk)| {
                    chunk
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|s| u64::from(i16::from_le_bytes(*s).unsigned_abs()))
                        .sum::<u64>()
                })
                .unwrap()
                .0;
            45 * SECOND + quiet * window + window / 2
        };
        let (part, rest) = pcm.split_at(cut);
        pcm = rest;
        Some(part)
    })
}

pub(crate) fn dictate(
    pcm: &[u8],
    trim: u8,
    debug: Option<&mut serde_json::Value>,
) -> Result<String, String> {
    if pcm.len() <= HEX_BYTES {
        return dictate_with(pcm, trim, debug, direct, usb_transcript);
    }
    let mut parts = Vec::new();
    let mut reports = Vec::new();
    for part in segments(pcm) {
        let mut report = serde_json::json!({"samples":part.len()/2});
        let result = dictate_with(
            part,
            trim,
            debug.is_some().then_some(&mut report),
            direct,
            usb_transcript,
        );
        reports.push(report);
        match result {
            Ok(text) => parts.push(text),
            Err(e) if e == no_speech(trim) => {}
            Err(e) => return Err(e),
        }
    }
    if let Some(data) = debug {
        data["segments"] = reports.into();
    }
    if parts.is_empty() {
        Err(no_speech(trim))
    } else {
        Ok(parts.join(" "))
    }
}

#[test]
fn long_take_has_contiguous_sample_aligned_hex_frames() {
    let pcm = vec![7; SECOND * 137];
    let parts: Vec<_> = segments(&pcm).collect();
    assert_eq!(parts.len(), 3);
    assert!(
        parts
            .iter()
            .all(|p| p.len() <= HEX_BYTES && p.len() % 2 == 0)
    );
    assert_eq!(parts.concat(), pcm);
    let header = file_header(1 << 32);
    assert_eq!(header.len(), 80);
    assert_eq!(&header[..4], b"RF64");
    assert_eq!(&header[28..36], &(1u64 << 32).to_le_bytes());
}

fn dictate_with(
    pcm: &[u8],
    trim: u8,
    mut debug: Option<&mut serde_json::Value>,
    api: impl FnOnce(&[u8]) -> Result<Option<String>, ()>,
    mut cli: impl FnMut(&[u8]) -> Result<Option<String>, String>,
) -> Result<String, String> {
    let started = Instant::now();
    let reply = api(pcm);
    let lost = reply.is_err();
    let mut first = reply.ok().flatten();
    let used_api = first.is_some();
    let result = with_retry(
        pcm,
        trim,
        started,
        if lost { 3 } else { 4 },
        debug.as_deref_mut(),
        |samples| {
            if let Some(text) = first.take() {
                return Ok((!text.is_empty()).then_some(text));
            }
            cli(samples)
        },
    );
    if let Some(data) = debug {
        if lost {
            data["hex_api_error"] = "No confirmed response".into();
        }
        data["hex_original"]["transport"] = if used_api { "api-segment" } else { "cli" }.into();
        if used_api {
            data["hex_original"]["model"] = "cohere_transcribe_2/de".into();
        }
        for key in ["hex_retry", "hex_retry_2", "hex_retry_3"] {
            if data.get(key).is_some() {
                data[key]["transport"] = "cli".into();
            }
        }
    }
    result
}

fn usb_transcript(pcm: &[u8]) -> Result<Option<String>, String> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let path = std::env::temp_dir().join(format!(
        "walkie-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| "Temporäre Datei nicht verfügbar")?;
    let outcome = (|| {
        file.write_all(&wav_header(pcm.len() as u32))
            .and_then(|_| file.write_all(pcm))
            .map_err(|_| "WAV-Schreibfehler")?;
        drop(file);
        let out = crate::process::run(Command::new(HEX).arg("transcribe").arg(&path), 30)
            .map_err(|_| "Hex antwortet nicht")?;
        if out.status.code() == Some(4)
            || (out.status.success() && out.stdout.iter().all(u8::is_ascii_whitespace))
        {
            return Ok(None);
        }
        if !out.status.success() {
            return Err("Hex konnte die USB-Aufnahme nicht lesen".into());
        }
        result(out.status.code(), &out.stdout).map(Some)
    })();
    std::fs::remove_file(&path).map_err(|_| "Temporäre Aufnahme konnte nicht gelöscht werden")?;
    outcome
}

pub struct Recording {
    child: Child,
    started: Instant,
}

fn result(code: Option<i32>, bytes: &[u8]) -> Result<String, String> {
    match code {
        Some(0) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| "Invalid Hex output")?
                .trim();
            if text.is_empty() {
                return Err("Keine Sprache erkannt".into());
            }
            Ok(text.into())
        }
        Some(4) => Err("Keine Sprache erkannt".into()),
        Some(3) => Err("Bitte Hex starten".into()),
        _ => Err("Hex ist belegt oder das Diktat wurde abgebrochen".into()),
    }
}

impl Recording {
    pub fn start() -> Result<Self, String> {
        // A printing start refuses an existing dictation and never pastes on its own.
        let child = Command::new(HEX)
            .args(["dictation", "start", "--print", "--raw"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Hex konnte nicht gestartet werden")?;
        Ok(Self {
            child,
            started: Instant::now(),
        })
    }

    pub fn finish(mut self) -> Result<String, String> {
        // Very short taps can release before Hex has handled the start request.
        let ready = self.started + Duration::from_millis(250);
        std::thread::sleep(ready.saturating_duration_since(Instant::now()));
        if self
            .child
            .try_wait()
            .map_err(|_| "Hex-Status unbekannt")?
            .is_none()
        {
            let stop = crate::process::run(Command::new(HEX).args(["dictation", "stop"]), 10);
            if !stop.is_ok_and(|s| s.status.success()) {
                // Hex may already be finishing the print request. Never issue a second
                // global stop: it could target a new dictation from another app.
                let output = crate::process::finish(self.child, Duration::from_secs(2))
                    .map_err(|_| "Keine Antwort · Aufnahmestatus in Hex prüfen")?;
                return result(output.status.code(), &output.stdout);
            }
        }
        let output = crate::process::finish(self.child, Duration::from_secs(30))
            .map_err(|_| "Hex antwortet nicht")?;
        result(output.status.code(), &output.stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_helper_and_lost_reply_have_different_retry_budgets() {
        for lost in [false, true] {
            let mut calls = 0;
            let mut data = serde_json::json!({});
            let result = dictate_with(
                &100i16.to_le_bytes(),
                55,
                Some(&mut data),
                |_| if lost { Err(()) } else { Ok(None) },
                |_| {
                    calls += 1;
                    Ok(None)
                },
            );
            assert!(result.is_err());
            assert_eq!(calls, if lost { 3 } else { 4 });
            assert_eq!(data.get("hex_retry_3").is_none(), lost);
        }
    }
    #[test]
    fn retry_only_on_no_speech_and_log_both_passes() {
        let mut data = serde_json::json!({});
        let pcm = 1000i16.to_le_bytes();
        let mut calls = 0;
        let text = with_retry(&pcm, 53, Instant::now(), 4, Some(&mut data), |bytes| {
            calls += 1;
            if calls == 1 {
                assert_eq!(bytes, pcm);
                Ok(None)
            } else {
                assert_eq!(bytes, 2818i16.to_le_bytes());
                Ok(Some("Hallo".into()))
            }
        })
        .unwrap();
        assert_eq!(text, "Hallo");
        assert_eq!(data["hex_original"]["error"], "Keine Sprache erkannt");
        assert_eq!(data["hex_retry"]["text"], "Hallo");
        for outcome in [Ok(Some("Original".to_string())), Err("Fehler".to_string())] {
            let mut once = Some(outcome);
            let _ = with_retry(&pcm, 53, Instant::now(), 4, None, |_| once.take().unwrap());
        }
    }
    #[test]
    fn four_distinct_attempts_then_trim_hint() {
        let mut peaks = vec![];
        let err = with_retry(&1000i16.to_le_bytes(), 49, Instant::now(), 4, None, |b| {
            peaks.push(i16::from_le_bytes(b.try_into().unwrap()));
            Ok(None)
        })
        .unwrap_err();
        assert_eq!(peaks, [1000, 2818, 5623, 26028]);
        assert!(err.contains("49 %") && err.contains("70 %"));
        assert!(no_speech(71).contains("75 %"));
        assert!(no_speech(95).contains("näher"));
    }
    #[test]
    fn gain_respects_negative_peaks_and_skips_duplicate_attempts() {
        for (sample, expected) in [(-20000i16, 2), (i16::MIN, 1), (0, 1)] {
            let mut count = 0;
            assert!(
                with_retry(
                    &sample.to_le_bytes(),
                    53,
                    Instant::now(),
                    4,
                    None,
                    |bytes| {
                        count += 1;
                        if count == 2 {
                            assert_eq!(bytes, (-26028i16).to_le_bytes());
                        }
                        Ok(None)
                    }
                )
                .is_err()
            );
            assert_eq!(count, expected);
        }
    }
    #[test]
    fn debug_wav_is_private_and_bit_exact() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "walkie-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = serde_json::json!({"fixture":true});
        let path = save(&dir, &[1, 2, 3, 4], Some(&data)).unwrap();
        assert_eq!(&std::fs::read(&path).unwrap()[44..], &[1, 2, 3, 4]);
        let json = path.with_extension("json");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&json).unwrap()).unwrap(),
            data
        );
        for file in [path, json] {
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            std::fs::remove_file(file).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn usb_header_is_original_rate_mono_pcm() {
        let h = wav_header(256);
        assert_eq!(h.len(), 44);
        assert_eq!(&h[24..28], &56250u32.to_le_bytes());
        assert_eq!(&h[40..], &256u32.to_le_bytes());
        assert_eq!(&h[20..24], &[1, 0, 1, 0]);
    }
    #[test]
    fn trims_printed_transcript() {
        assert_eq!(result(Some(0), b" Hallo\n").unwrap(), "Hallo");
    }
    #[test]
    fn silence_is_not_a_draft() {
        assert!(result(Some(4), b"").is_err());
        assert!(result(Some(0), b"\n").is_err());
    }
    #[test]
    fn busy_is_not_a_draft() {
        assert!(result(Some(1), b"busy").is_err());
    }
}
