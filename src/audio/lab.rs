use super::{Take, direct, save};
use crate::Language;
use std::sync::Arc;

// Keep transcripts and paths separate so switching language can refresh
// a completed comparison without running Hex again.
pub enum Report {
    Message(&'static str),
    Saved(std::path::PathBuf),
    Comparison {
        original: Result<String, &'static str>,
        adjusted: Result<String, &'static str>,
        mode: &'static str,
        boost: f32,
    },
}

impl Report {
    pub fn render(&self, lang: Language) -> String {
        match self {
            Self::Message(msg) => lang.text(msg).into(),
            Self::Saved(path) => format!("{}\n{}", lang.text("Original gesichert"), path.display()),
            Self::Comparison {
                original,
                adjusted,
                mode,
                boost,
            } => format!(
                "A · Original\n{}\n\nB · {} +{boost:.1} dB\n{}",
                original.as_deref().unwrap_or_else(|e| lang.text(e)),
                lang.text(mode),
                adjusted.as_deref().unwrap_or_else(|e| lang.text(e)),
            ),
        }
    }
}

#[derive(Clone)]
pub struct Clip {
    pcm: Arc<[u8]>,
    trim: u8,
    rejected: Option<&'static str>,
}

impl Clip {
    pub fn from_take(take: &Take) -> Self {
        Self {
            pcm: Arc::from(take.pcm.as_slice()),
            trim: take.trim,
            rejected: take.rejected,
        }
    }

    pub fn describe(&self, lang: Language) -> String {
        format!(
            "{} · {:.1} s · {} {} %",
            lang.text("Letzte Aufnahme"),
            self.pcm.len() as f32 / (2 * crate::usb_meter::RATE) as f32,
            lang.text("Regler"),
            self.trim
        )
    }

    pub fn export(&self) -> Report {
        let Some(home) = std::env::home_dir() else {
            return Report::Message("Kein Benutzerordner");
        };
        let info = serde_json::json!({"source":"RAM","trim_percent":self.trim,"rate_hz":crate::usb_meter::RATE,"software_gain_db":0,"rejected":self.rejected});
        match save(
            &home.join("Library/Application Support/Walkie/Debug"),
            &self.pcm,
            Some(&info),
        ) {
            Ok(path) => Report::Saved(path),
            Err(_) => Report::Message("Export unvollständig · Speicher prüfen"),
        }
    }

    pub fn peaks(&self) -> Vec<f32> {
        let block = (self.pcm.len() / 2).div_ceil(96).max(1);
        self.pcm
            .chunks(2 * block)
            .map(|buf| {
                buf.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs())
                    .max()
                    .unwrap_or(0) as f32
                    / 32768.
            })
            .collect()
    }

    pub fn compare(&self, gain: Option<u8>) -> Report {
        if let Some(reason) = self.rejected {
            return Report::Message(reason);
        }
        // Both runs use the same timed model, without CLI files or gain retries.
        let render = |pcm: &[u8]| match direct(pcm) {
            Ok(Some(text)) if text.is_empty() => Err("Keine Sprache erkannt"),
            Ok(Some(text)) => Ok(text),
            _ => Err("Hex-API nicht verfügbar"),
        };
        let original = render(&self.pcm);
        let (processed, boost) = if let Some(db) = gain {
            let factor = 10f32.powf(db as f32 / 20.);
            (
                self.pcm
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|v| {
                        ((i16::from_le_bytes([v[0], v[1]]) as f32 * factor).round() as i16)
                            .to_le_bytes()
                    })
                    .collect(),
                db as f32,
            )
        } else {
            adaptive(&self.pcm)
        };
        let adjusted = if boost == 0. {
            original.clone()
        } else {
            render(&processed)
        };
        let mode = if gain.is_some() {
            "Manuell"
        } else {
            "Adaptiv · max."
        };
        Report::Comparison {
            original,
            adjusted,
            mode,
            boost,
        }
    }
}

// Bidirectional lookahead over 100 ms blocks. Each ramp is limited by both
// neighbouring blocks so a loud onset never inherits the preceding boost.
fn adaptive(pcm: &[u8]) -> (Vec<u8>, f32) {
    const N: usize = crate::usb_meter::RATE as usize / 10;
    let samples = pcm.as_chunks::<2>().0;
    let gains: Vec<f32> = samples
        .chunks(N)
        .map(|block| {
            let mut power = 0.;
            let mut peak = 0f32;
            for pair in block {
                let x = f32::from(i16::from_le_bytes(*pair));
                power += x * x;
                peak = peak.max(x.abs());
            }
            let rms = (power / block.len() as f32).sqrt();
            let db = 20. * (rms.max(1.) / 32768.).log10();
            let boost = (-36. - db).clamp(0., 12.) * ((db + 66.) / 12.).clamp(0., 1.);
            10f32.powf(boost / 20.).min(26028. / peak.max(1.)).max(1.)
        })
        .collect();
    let mut out = Vec::with_capacity(pcm.len());
    let mut max_gain = 1f32;
    for (i, block) in samples.chunks(N).enumerate() {
        let start = gains[i.saturating_sub(1)].min(gains[i]);
        let end = gains[(i + 1).min(gains.len() - 1)].min(gains[i]);
        for (j, pair) in block.iter().enumerate() {
            let gain = start + (end - start) * j as f32 / block.len() as f32;
            max_gain = max_gain.max(gain);
            let x = f32::from(i16::from_le_bytes(*pair));
            out.extend_from_slice(&((x * gain).round() as i16).to_le_bytes());
        }
    }
    (out, 20. * max_gain.log10())
}

#[test]
fn quiet_passage_gets_gain_without_modifying_loud_audio_or_silence() {
    let n = crate::usb_meter::RATE as usize / 10;
    let pcm: Vec<_> = [0i16, 30000, 90, 90, 90, -32768, 3]
        .into_iter()
        .flat_map(|x| std::iter::repeat_n(x, n))
        .flat_map(i16::to_le_bytes)
        .collect();
    let (b, gain) = adaptive(&pcm);
    assert_eq!(b.len(), pcm.len());
    assert_eq!(b[..4 * n], pcm[..4 * n]);
    assert_eq!(b[10 * n..], pcm[10 * n..]);
    assert!((gain - 12.).abs() < 0.01);
    assert!(i16::from_le_bytes([b[6 * n], b[6 * n + 1]]) > 300);
}
