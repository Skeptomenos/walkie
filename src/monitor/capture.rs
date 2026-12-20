use super::{Panel, Port, Reading};
use crate::usb_meter::{Meter, PACKET};
use std::{
    io::{BufReader, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const READER: &str = include_str!("walkie_reader.py");
type Result<T> = std::result::Result<T, &'static str>;

pub(crate) enum Capture {
    Ready,
    Started(u64),
    Level(u16, super::Twin),
    Finished(Result<crate::audio::Take>),
}
pub(super) struct Request {
    history: Option<std::path::PathBuf>,
    lab: Arc<AtomicBool>,
    debug: bool,
    events: mpsc::Sender<Capture>,
    cancel: Arc<AtomicBool>,
    transport: Arc<AtomicU8>,
    latch_mask: u8,
    led: crate::lights::Profile,
    profile: usize,
    raw: bool,
}

impl Panel {
    pub(crate) fn request(
        &self,
        cancel: Arc<AtomicBool>,
        debug: bool,
        transport: Arc<AtomicU8>,
        desktop: &crate::controls::Desktop,
        raw: bool,
        history: Option<std::path::PathBuf>,
    ) -> Result<mpsc::Receiver<Capture>> {
        let (events, rx) = mpsc::channel();
        self.requests
            .send(Request {
                history,
                lab: self.lab.clone(),
                events,
                cancel,
                debug,
                transport,
                latch_mask: desktop.latch_mask(),
                led: desktop.lights.profiles[desktop.profile],
                profile: desktop.profile,
                raw,
            })
            .map_err(|_| "USB nicht verfügbar")?;
        Ok(rx)
    }
}

struct Console<'a>(BufReader<&'a mut std::fs::File>);
impl Console<'_> {
    fn send(&mut self, command: &str) -> Result<()> {
        let file = self.0.get_mut();
        let line = format!("{command}\r");
        let mut pending = line.as_bytes();
        let start = Instant::now();
        while !pending.is_empty() && start.elapsed() < Duration::from_secs(2) {
            match file.write(pending) {
                Ok(0) => return Err("USB getrennt"),
                Ok(n) => pending = &pending[n..],
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(_) => return Err("USB-Schreibfehler"),
            }
        }
        pending.is_empty().then_some(()).ok_or("USB-Schreibfehler")
    }
    fn take(&mut self, mut bytes: &mut [u8]) -> Result<()> {
        let start = Instant::now();
        while !bytes.is_empty() {
            match self.0.read(bytes) {
                Ok(0) => return Err("USB getrennt"),
                Ok(n) => bytes = &mut bytes[n..],
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(2) =>
                {
                    std::thread::sleep(Duration::from_micros(400))
                }
                Err(_) => return Err("Keine USB-Antwort"),
            }
        }
        Ok(())
    }
    fn prompt(&mut self) -> Result<String> {
        self.read_prompt(&[])
    }
    fn read_prompt(&mut self, prefix: &[u8]) -> Result<String> {
        let mut reply = prefix.to_vec();
        while reply.len() < 16384 {
            let mut b = [0];
            self.take(&mut b)?;
            reply.push(b[0]);
            if reply.ends_with(b">>> ") {
                let text = String::from_utf8(reply).map_err(|_| "USB-Datenfehler")?;
                if text.contains("Traceback") || text.contains("SyntaxError:") {
                    return Err(reader_error(&text));
                }
                return Ok(text);
            }
        }
        Err("USB-Antwort zu lang")
    }
    fn command(&mut self, cmd: &str) -> Result<String> {
        self.send(cmd)?;
        self.prompt()
    }
}

fn reader_error(text: &str) -> &'static str {
    // Only surface known diagnostics. Console output can contain binary data
    // or echoed commands and should never reach the user or a log verbatim.
    match text.trim_end_matches(">>> ").lines().last() {
        Some("ValueError: overrun") => "USB-Puffer voll · erneut drücken",
        Some("ValueError: deadline") => "Keine USB-Antwort",
        Some("ValueError: short write") => "USB-Schreibfehler",
        Some("ValueError: phase") => "USB-Start nicht bestätigt",
        Some("ValueError: control" | "ValueError: source" | "ValueError: reserved") => {
            "USB-Reader belegt · neu verbinden"
        }
        _ if text.contains("MemoryError:") => "Mikrofon-Speicher voll · neu verbinden",
        _ => "Reader vom Mikrofon abgelehnt",
    }
}

#[test]
fn classify_reader_failures_without_echoing_input() {
    assert_eq!(
        reader_error("Traceback\r\nValueError: overrun\r\n>>> "),
        "USB-Puffer voll · erneut drücken"
    );
    assert_eq!(
        reader_error("Traceback\r\nMemoryError: allocation failed\r\n>>> "),
        "Mikrofon-Speicher voll · neu verbinden"
    );
    assert_eq!(
        reader_error("Traceback\r\nprivate payload\r\n>>> "),
        "Reader vom Mikrofon abgelehnt"
    );
}

const NO_INPUT: &str = "Kein USB-Ton · Griff halten";

fn missing_input(meter: &Meter) -> bool {
    // Both channels on the resting EP-2350 stayed at a peak of 8 even
    // during test tones. Never cut off a take that has already seen audio.
    meter.packets >= 880 && meter.max_grip < 25 && meter.peak <= 8
}

#[test]
fn idle_floor_only_stops_a_silent_open_grip() {
    let mut m = Meter::default();
    m.peak = 8;
    m.packets = 879;
    assert!(!missing_input(&m));
    m.packets += 1;
    assert!(missing_input(&m));
    m.max_grip = 100;
    assert!(!missing_input(&m));
    m.max_grip = 0;
    m.peak = 12;
    assert!(!missing_input(&m));
}

fn rejection(meter: &Meter) -> Option<&'static str> {
    // At most two short rings or 0.2% of recorded audio, whichever is
    // greater. Larger losses go to review, never straight into an editor.
    if meter.sequence_errors != 0
        || meter.missing_blocks > (u64::from(meter.packets) * 4 / 500).max(32)
        || meter.timing_errors as usize != meter.gaps.len()
        || meter
            .gaps
            .iter()
            .any(|&(_, lost, _)| !matches!(lost, 16 | 32))
    {
        Some("USB-Aussetzer · bitte wiederholen")
    } else if meter.seconds() < 0.25 || meter.peak <= 10 || meter.rms_db().is_none() {
        Some("Zu kurz oder stumm · Regler prüfen")
    } else {
        None
    }
}

#[test]
fn beyond_one_minute_survives_but_gaps_still_fail() {
    let mut meter = Meter::default();
    let mut packet = [0; PACKET];
    packet[..4].copy_from_slice(b"WL01");
    packet[20] = 128;
    for seq in 0..55_000u32 {
        packet[4..8].copy_from_slice(&seq.to_le_bytes());
        for i in 0..4 {
            let pos = 16 + i * 68;
            let micros = (4 * seq + i as u32) * 5120 / 9;
            packet[pos..pos + 4].copy_from_slice(&micros.to_le_bytes());
        }
        meter.push(&packet).unwrap();
    }
    assert_eq!(rejection(&meter), None);
    assert!(meter.seconds() > 120.);
    meter.timing_errors = 1;
    assert!(rejection(&meter).unwrap().contains("USB-Aussetzer"));
    meter.gaps.push((128, 16, 9671));
    assert_eq!(rejection(&meter), None);
    meter.gaps.push((512, 16, 9671));
    meter.timing_errors = 2;
    assert_eq!(rejection(&meter), None);
    meter.sequence_errors = 1;
    assert!(rejection(&meter).is_some());
    meter.sequence_errors = 0;
    meter.gaps[1].1 = 33;
    assert!(rejection(&meter).is_some());
    meter.gaps[1].1 = 16;
    meter.gaps.push((768, 16, 9671));
    meter.timing_errors = 3;
    meter.missing_blocks = 48;
    assert_eq!(rejection(&meter), None);
    meter.packets = 3000;
    assert!(rejection(&meter).is_some());
}

fn record(
    port: &mut Port,
    job: &Request,
    wake: &rune::Waker,
    mut checkpoint: crate::history::Checkpoint,
) -> Result<crate::audio::Take> {
    let cancel = &job.cancel;
    let debug = job.debug;
    let mut trace = debug.then(|| Vec::with_capacity(2640));
    let started = std::time::SystemTime::now();
    if let Ok(mut log) = port.3.journal.lock() {
        log.start(debug);
    }
    port.4 = u32::MAX;
    let mut link = Console(BufReader::new(&mut port.0));
    let latch = if job.transport.load(Ordering::Relaxed) == 1 {
        "True"
    } else {
        "False"
    };
    let command = format!(
        "_walkie_lab['stream'](0,True,{latch},{},({},{}),fx_pos,sam_pos,{})",
        job.latch_mask,
        crate::lights::reader(job.led[1]),
        crate::lights::reader(job.led[2]),
        if debug { "True" } else { "False" }
    );
    link.send(&command)?;
    let mut echo = vec![0; command.len() + 2];
    link.take(&mut echo)?;
    if echo != format!("{command}\r\n").as_bytes() {
        return Err("USB-Start nicht bestätigt");
    }
    let mut meter = Meter::default();
    let mut pcm = Vec::new();
    let mut interrupted = false;
    let mut silent = false;
    loop {
        let mut packet = [0; PACKET];
        link.take(&mut packet[..4])?;
        if &packet[..4] == b"WALK" {
            let trailer = link.prompt()?;
            // Ctrl-C may land between a complete packet write and sent += 1.
            if !(trailer.starts_with(&format!("IE_DONE {} True\r\n", meter.packets))
                || interrupted
                    && trailer.starts_with(&format!(
                        "IE_DONE {} True\r\n",
                        meter.packets.saturating_sub(1)
                    )))
            {
                return Err("USB-Abschluss nicht bestätigt");
            }
            if cancel.load(Ordering::Relaxed) {
                checkpoint.discard(job.history.as_deref());
                return Err("Abgebrochen");
            }
            if silent {
                checkpoint.discard(job.history.as_deref());
                return Err(NO_INPUT);
            }
            checkpoint.push(&pcm, true);
            let rejected = rejection(&meter);
            let review = rejected == Some("USB-Aussetzer · bitte wiederholen")
                && meter.seconds() >= 0.25
                && meter.peak > 10
                && !job.raw;
            let metadata=trace.map(|samples|serde_json::json!({
                "started_unix_ms":started.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),
                "device":"EP-2350","firmware":"1.1.2","reader":"WL01","rate_hz":crate::usb_meter::RATE,
                "format":"mono s16le","software_gain_db":0,"seconds":meter.seconds(),
                "peak_pcm":meter.peak,"rms_dbfs":meter.rms_db(),"clipped":meter.clipped,
                "packets":meter.packets,"sequence_errors":meter.sequence_errors,
                "timing_errors":meter.timing_errors,"estimated_missing_blocks":meter.missing_blocks,
                "gap_columns":["sample_offset","estimated_missing_blocks","delta_us"],"gaps":meter.gaps,
                "led_profile":crate::controls::PROFILES[job.profile],
                "led_rules":crate::lights::rules(job.led),
                "led_readback":"PWM enable bits, not optical. Bit 0 = lamp 1. FX 1 unknown; FX valid mask 14, SAM valid mask 15. Commands ignored when manual=0.",
                "trace_columns":["sample_offset","trim_adc","grip_0_255","keys_mask","fx_at_setup_plus_one","sample_at_setup","continuous","manual","fx_command","sam_command","brightness_pct","fx_pwm_on","sam_pwm_on"],
                "trace":samples,"trim_endpoints":[11,4089],"rejected":rejected,"review_only":review
            }));
            return Ok(crate::audio::Take {
                history: Box::new(crate::history::Entry {
                    review,
                    id: checkpoint.id,
                    peak: meter.peak,
                    clipped: meter.clipped,
                    gaps: meter.timing_errors.saturating_add(meter.sequence_errors),
                    trim: super::trim_percent(meter.trim),
                    ..Default::default()
                }),
                trim: super::trim_percent(meter.trim),
                pcm,
                gaps: meter.gaps,
                metadata,
                rejected,
            });
        }
        if &packet[..4] != b"WL01" {
            if let Err(e) = link.read_prompt(&packet[..4])
                && e != "Reader vom Mikrofon abgelehnt"
            {
                return Err(e);
            }
            return Err("USB-Stream unterbrochen");
        }
        link.take(&mut packet[4..])?;
        meter.push(&packet).map_err(|_| "Ungültiges Audiopaket")?;
        let latched = packet[14] & 1 != 0;
        if latched {
            let _ = job
                .transport
                .compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed);
        }
        if !interrupted && latched && missing_input(&meter) {
            silent = true;
        }
        if !interrupted
            && (silent
                || job.transport.load(Ordering::Relaxed) == 2
                || cancel.load(Ordering::Relaxed))
        {
            // MicroPython raises KeyboardInterrupt inside stream; its finally
            // restores DMA before acknowledging the last complete packet.
            link.0
                .get_mut()
                .write_all(&[3])
                .map_err(|_| "USB-Schreibfehler")?;
            interrupted = true;
        }
        // 15 packets at 128 samples each: one envelope point every 34 ms.
        if meter.packets.is_multiple_of(15) && !cancel.load(Ordering::Relaxed) {
            let twin = super::Twin {
                trim: Some(super::trim_percent(meter.trim)),
                grip: f32::from(packet[10]) / 255.,
                buttons: [4, 2, 1].map(|mask| packet[11] & mask != 0),
                fx: if packet[15] != 0 {
                    packet[15]
                } else {
                    packet[12]
                },
                sample: if packet[15] != 0 {
                    128 | (packet[13] >> 4)
                } else {
                    packet[13] + 1
                },
            };
            let peak = std::mem::take(&mut meter.window_peak);
            if job.events.send(Capture::Level(peak, twin)).is_ok() {
                wake();
            }
        }
        if let Some(trace) = &mut trace
            && (meter.packets - 1).is_multiple_of(10)
        {
            trace.push([
                u64::from(meter.packets - 1) * 128,
                meter.trim.into(),
                packet[10].into(),
                packet[11].into(),
                packet[12].into(),
                (packet[13] & 15).into(),
                latched.into(),
                (packet[15] >> 7).into(),
                (packet[15] & 15).into(),
                (packet[13] >> 4).into(),
                if packet[15] & 128 == 0 {
                    0
                } else {
                    u64::from(job.led[1 + usize::from(latched)].3) * 25
                },
                (packet[14] & 14).into(),
                (packet[14] >> 4).into(),
            ]);
        }
        if !cancel.load(Ordering::Relaxed) {
            for block in packet[16..].as_chunks::<68>().0 {
                pcm.extend_from_slice(&block[4..]);
            }
            checkpoint.push(&pcm, false);
        }
    }
}

fn prepare(port: &mut Port) -> Result<()> {
    let mut link = Console(BufReader::new(&mut port.0));
    if !link
        .command(
            "print('_walkie_lab' not in globals() or _walkie_lab.get('owner')=='walkie-wl01')",
        )?
        .contains("\r\nTrue\r\n")
    {
        return Err("USB-Reader belegt · neu verbinden");
    }
    link.command("_walkie_lab=dict(owner='walkie-wl01',ui=ui,fx_pos=fx_pos,sam_pos=sam_pos)")?;
    for part in READER.trim().split("\n\n") {
        let code = part
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .map(|l| {
                let body = l.trim_start();
                format!("{}{}", " ".repeat((l.len() - body.len()) / 4), body)
            })
            .collect::<Vec<_>>()
            .join("\n");
        if let Err(e) = link.command(&format!("exec({code:?},_walkie_lab)")) {
            let _ = link.command("del _walkie_lab");
            return Err(e);
        }
    }
    Ok(())
}

pub(super) fn run(
    job: Request,
    port: Result<&mut Port>,
    wake: &rune::Waker,
    tx: &mpsc::SyncSender<Reading>,
) {
    let result = port.and_then(|port| {
        if job.cancel.load(Ordering::Relaxed) {
            return Err("Abgebrochen");
        }
        prepare(port)?;
        let mut released = false;
        let result = loop {
            if job.cancel.load(Ordering::Relaxed) {
                break Err("Abgebrochen");
            }
            let sample = match port.read_sample(job.lab.load(Ordering::Relaxed)) {
                Ok(s) => s,
                Err(e) => break Err(e),
            };
            let _ = tx.try_send(Ok((sample, Instant::now())));
            wake();
            if !released && sample.raw < 0.1 {
                released = true;
                let _ = job.events.send(Capture::Ready);
                wake();
            }
            if released && (sample.raw >= 0.3 || job.transport.load(Ordering::Relaxed) == 1) {
                let checkpoint = crate::history::Checkpoint::start(job.history.clone());
                if job.cancel.load(Ordering::Relaxed)
                    || job.events.send(Capture::Started(checkpoint.id)).is_err()
                {
                    checkpoint.discard(job.history.as_deref());
                    break Err("Abgebrochen");
                }
                wake();
                break record(port, &job, wake, checkpoint);
            }
            std::thread::sleep(Duration::from_millis(12));
        };
        Console(BufReader::new(&mut port.0)).command("del _walkie_lab")?;
        // The worker reads sensors again before the UI receives Finished.
        // Replace the stale standby frame before that first read.
        if result.is_ok() && !job.raw && !job.cancel.load(Ordering::Relaxed) {
            port.3
                .set(crate::lights::frame(job.led[3], 0), 3, job.debug);
        }
        result
    });
    let _ = job.events.send(Capture::Finished(result));
    wake();
}
