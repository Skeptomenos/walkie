use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HEX: &str = "/opt/homebrew/bin/hex";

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
            let stop = Command::new(HEX)
                .args(["dictation", "stop"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !stop.is_ok_and(|s| s.success()) {
                // Hex may already be finishing the print request. Never issue a second
                // global stop: it could target a new dictation from another app.
                let deadline = Instant::now() + Duration::from_secs(2);
                while self
                    .child
                    .try_wait()
                    .map_err(|_| "Hex-Status unbekannt")?
                    .is_none()
                {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Err("Keine Antwort · Aufnahmestatus in Hex prüfen".into());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
        let output = self
            .child
            .wait_with_output()
            .map_err(|_| "Hex antwortet nicht")?;
        result(output.status.code(), &output.stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
