use crate::{Phase, State};
use std::time::Instant;

pub const EVENTS: [&str; 7] = [
    "Bereit",
    "Griffaufnahme",
    "Daueraufnahme",
    "Hex verarbeitet",
    "Eingefügt",
    "Kein USB-Ton",
    "Hintergrundentwurf",
];
pub const PATTERNS: [&str; 9] = [
    "Original",
    "Dauerlicht",
    "Blinken",
    "Doppelblitz",
    "Lauflicht",
    "Rückwärts",
    "Pendel",
    "Aus",
    "Kurzer Impuls",
];
// Pattern, eight-bit lamp selection, tempo, brightness in quarters.
pub type Rule = (u8, u8, u8, u8);
pub type Profile = [Rule; 7];
pub fn rules(profile: Profile) -> serde_json::Value {
    serde_json::Value::Object(EVENTS.iter().zip(profile).map(|(&event,(mode,mask,tempo,level))|{
        (event.to_owned(),serde_json::json!({"pattern":PATTERNS[mode as usize],"fx":mask&15,"sam":mask>>4,"tempo":(["slow","normal","fast"][tempo as usize]),"brightness_pct":level*25}))
    }).collect())
}
pub const STANDARD: Profile = [
    (0, 255, 1, 1),
    (2, 2, 1, 2),
    (4, 15, 1, 2),
    (3, 144, 0, 1),
    (8, 240, 1, 2),
    (3, 255, 1, 2),
    (2, 128, 0, 1),
];
pub struct Lights {
    pub profiles: [Profile; 5],
    pub event: usize,
    pub notice: Option<(usize, Instant)>,
    pub paused: bool,
    pub failed: bool,
}
impl Default for Lights {
    fn default() -> Self {
        Self {
            profiles: [STANDARD; 5],
            event: 2,
            notice: None,
            paused: false,
            failed: false,
        }
    }
}
impl Lights {
    pub fn load(&mut self, path: &std::path::Path, legacy: u8) {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(p) = serde_json::from_slice::<[Profile; 5]>(&bytes)
                && p.iter()
                    .flatten()
                    .all(|&(m, b, t, l)| m < 9 && b != 0 && t < 3 && (1..=4).contains(&l))
            {
                self.profiles = p;
            } else {
                self.failed = true;
            }
        } else {
            for p in &mut self.profiles {
                p[2].0 = [4, 5, 1, 0][legacy as usize];
            }
        }
    }
    pub fn flash(&mut self, event: usize) {
        self.notice = Some((event, Instant::now()));
    }
}

// One cycle shared by the desktop preview, idle USB commands and the RAM reader.
pub fn cycle((mode, mask, speed, level): Rule) -> (Vec<u8>, u32, u8) {
    let mut lamps: Vec<u8> = (0..8).map(|i| 1 << i).filter(|v| mask & v != 0).collect();
    let (frames, ms) = match mode {
        0 => (vec![], 160),
        1 => (vec![mask], 160),
        2 => (vec![mask, 0], 500),
        3 => (vec![mask, 0, mask, 0, 0, 0, 0, 0, 0], 180),
        4..=6 => {
            if mode == 5 {
                lamps.reverse();
            }
            if mode == 6 && lamps.len() > 2 {
                lamps.extend(
                    (1..lamps.len() - 1)
                        .rev()
                        .map(|i| lamps[i])
                        .collect::<Vec<_>>(),
                );
            }
            (lamps, 160)
        }
        8 => (vec![mask, mask, 0, 0, 0, 0, 0, 0, 0], 200),
        _ => (vec![0], 160),
    };
    (frames, ms * [16, 10, 8][speed as usize] / 10, level)
}
pub fn frame(rule: Rule, ms: u32) -> Option<(u8, u8)> {
    let (frames, step, level) = cycle(rule);
    if frames.is_empty() {
        None
    } else {
        Some((frames[(ms / step) as usize % frames.len()], level))
    }
}
pub fn reader(rule: Rule) -> String {
    let (frames, step, level) = cycle(rule);
    format!(
        "({frames:?},{},{})",
        (step * 5625 + 64000) / 128000,
        f32::from(level) / 4.
    )
}
impl State {
    pub fn edit_lights(&mut self, edit: impl FnOnce(&mut Profile, usize)) {
        let d = &mut self.desktop;
        edit(&mut d.lights.profiles[d.profile], d.lights.event);
        self.standby = None;
        d.lights.failed = d.save_lights().is_err();
    }
    pub fn update_lights(&self, now: f64) {
        let Some(panel) = &self.sensors else { return };
        if matches!(self.phase, Phase::Usb(..)) && !self.background.suspended() {
            return;
        }
        let d = &self.desktop;
        let (event, ms) = if let Some((id, start)) = d.lights.notice.filter(|(id, t)| match id {
            3 => matches!(self.phase, Phase::Transcribing(_)) && !self.raw,
            4 => t.elapsed().as_millis() < 750,
            _ => t.elapsed().as_millis() < 3000,
        }) {
            (id, start.elapsed().as_millis() as u32)
        } else {
            (
                match self.phase {
                    Phase::Transcribing(_) if !self.raw => 3,
                    Phase::Recording(_, _) => 1,
                    _ if !self.background.recovery.is_empty() => 6,
                    _ => 0,
                },
                (now * 1000.) as u32,
            )
        };
        panel.lights(
            if self.background.suspended() {
                None
            } else {
                frame(d.lights.profiles[d.profile][event], ms)
            },
            event,
            self.debug,
        );
    }
}
#[test]
fn both_banks_and_timing() {
    assert_eq!(cycle(STANDARD[2]).0, [1, 2, 4, 8]);
    assert_eq!(cycle((6, 146, 1, 1)).0, [2, 16, 128, 16]);
    assert_eq!(cycle((5, 240, 1, 4)).0, [128, 64, 32, 16]);
    assert_eq!(frame(STANDARD[0], 0), None);
    assert_eq!(frame(STANDARD[1], 500), Some((0, 2)));
    assert_eq!(reader(STANDARD[2]), "([1, 2, 4, 8],7,0.5)");
}
