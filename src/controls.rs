use super::*;
use std::time::{Duration, Instant};
pub const PROFILES: [&str; 5] = ["Standard", "Schreiben", "Code", "Chat", "Frei"];
pub const GESTURES: [&str; 4] = ["Einfach", "Doppelt", "Halten", "Beim Diktieren"];
pub const CONTINUOUS: usize = 12;
pub const ACTIONS: [&str; 13] = [
    "Absenden",
    "Rückgängig",
    "Einfügen",
    "Absatz",
    "Tab",
    "Escape",
    "Alles markieren",
    "Leerzeichen",
    "Kopieren",
    "Nächstes Profil",
    "Voriges Profil",
    "Unbelegt",
    "Daueraufnahme",
];
type Map = [[[usize; 3]; 4]; 5];
fn defaults() -> Map {
    let mut m = [[[11; 3]; 4]; 5];
    for (profile, keys) in m
        .iter_mut()
        .zip([[0, 1, 2], [3, 1, 2], [4, 5, 2], [0, 3, 2]])
    {
        profile[0] = keys
    }
    m[0][1][0] = CONTINUOUS;
    m[0][2][2] = CONTINUOUS;
    m[0][3][2] = CONTINUOUS;
    m
}
#[derive(Default)]
pub struct Desktop {
    pub lights: lights::Lights,
    pub language: Language,
    pub dragging: Option<usize>,
    pub drop_target: Option<usize>,
    pub signal: bool,
    pub page: usize,
    pub menu: usize,
    pub indicator_picker: bool,
    pub preview_tick: u32,
    pub last: String,
    pub undo: Option<String>,
    pub test: bool,
    pub sample: String,
    pub feedback: String,
    pub highlighted: bool,
    presses: [Option<(Instant, bool)>; 3],
    taps: [Option<Instant>; 3],
    scope: Option<(bool, bool, bool, usize)>,
    armed: [bool; 3],
    targets: [Option<background::Field>; 3],
    pub select_draft: bool,
    pub selected: Option<usize>,
    pub profile: usize,
    pub gesture: usize,
    bindings: Option<Map>,
    previous: Option<Map>,
}
impl Desktop {
    pub fn end_drag(&mut self) {
        self.dragging = None;
        self.drop_target = None;
    }
    pub fn clear_test(&mut self) {
        self.sample.clear();
        self.feedback.clear();
        self.highlighted = false;
        self.presses = [None; 3];
        self.taps = [None; 3];
    }
    fn preview(&mut self, slot: usize, gesture: usize) {
        let a = self.bindings.unwrap_or_else(defaults)[self.profile][gesture][slot];
        let lang = self.language;
        self.feedback = format!(
            "{} · {}",
            lang.text(GESTURES[gesture]),
            lang.text(ACTIONS[a])
        );
        if self.highlighted && matches!(a, 2 | 3 | 4 | 7) {
            self.sample.clear()
        }
        self.highlighted = a == 6;
        match a {
            0 => {
                self.sample.clear();
                self.feedback = lang.text("Absenden simuliert").into()
            }
            1 => self.sample.clear(),
            2 => self.sample.push_str(lang.text("Testdiktat. ")),
            3 => self.sample.push('\n'),
            4 => self.sample.push('\t'),
            7 => self.sample.push(' '),
            8 => self.feedback = lang.text("Kopieren simuliert").into(),
            9 | 10 => {
                self.feedback = format!(
                    "{} → {}",
                    lang.text("Profil"),
                    lang.text(PROFILES[(self.profile + if a == 9 { 1 } else { 4 }) % 5])
                )
            }
            _ => {}
        }
    }
    fn gestures(&mut self, t: monitor::Twin, now: Instant) -> [Option<usize>; 3] {
        let mut result = [None; 3];
        for (i, pressed) in t.buttons.into_iter().enumerate() {
            if pressed {
                self.presses[i].get_or_insert((now, t.grip >= 0.3));
            } else if let Some((start, grip)) = self.presses[i].take() {
                if grip || now.duration_since(start) >= Duration::from_millis(520) {
                    self.taps[i] = None;
                    result[i] = Some(if grip { 3 } else { 2 });
                } else if self.taps[i]
                    .take()
                    .is_some_and(|first| start.duration_since(first) <= Duration::from_millis(280))
                {
                    result[i] = Some(1);
                } else {
                    self.taps[i] = Some(now)
                }
            }
            if !pressed
                && self.taps[i]
                    .is_some_and(|first| now.duration_since(first) > Duration::from_millis(280))
            {
                self.taps[i] = None;
                result[i] = Some(0);
            }
        }
        result
    }
    #[cfg(test)]
    pub fn test_buttons(&mut self, twin: Option<monitor::Twin>, now: Instant) {
        for (slot, g) in self.gestures(twin.unwrap(), now).into_iter().enumerate() {
            if let Some(g) = g {
                self.preview(slot, g)
            }
        }
    }
    fn mapping(&self, gesture: usize, slot: usize) -> usize {
        self.bindings.unwrap_or_else(defaults)[self.profile][gesture][slot]
    }
    pub fn latch_mask(&self) -> u8 {
        (0..3)
            .filter(|&i| self.mapping(3, i) == CONTINUOUS)
            .fold(0, |bits, i| bits | (4 >> i))
    }
    pub fn keys(&self) -> [usize; 3] {
        self.bindings.unwrap_or_else(defaults)[self.profile]
            [if self.page == 1 { self.gesture } else { 0 }]
    }
    fn path() -> Option<std::path::PathBuf> {
        Some(std::env::home_dir()?.join("Library/Application Support/Walkie/controls-v1.json"))
    }
    pub fn load(&mut self) {
        let legacy = Self::path()
            .and_then(|p| std::fs::read(p.with_file_name("continuous-led")).ok())
            .and_then(|data| data.first().copied())
            .filter(|v| *v <= 3)
            .unwrap_or_default();
        if let Some(path) = Self::path() {
            self.lights
                .load(&path.with_file_name("lights-v1.json"), legacy);
        }
        let Some(data) = Self::path().and_then(|p| std::fs::read(p).ok()) else {
            return;
        };
        if let Ok((index, map)) = serde_json::from_slice::<(usize, Map)>(&data)
            && index < PROFILES.len()
            && map.iter().flatten().flatten().all(|i| *i < ACTIONS.len())
        {
            self.profile = index;
            self.bindings = Some(map);
        }
    }
    fn save(&self) -> std::io::Result<()> {
        if cfg!(test) || std::env::args().skip(1).any(|a| a.starts_with("--")) {
            return Ok(());
        }
        let path = Self::path().ok_or_else(|| std::io::Error::other("HOME"))?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(&(self.profile, self.bindings.unwrap_or_else(defaults)))?,
        )?;
        std::fs::rename(tmp, path)
    }
    pub fn save_lights(&self) -> std::io::Result<()> {
        if cfg!(test) || std::env::args().skip(1).any(|a| a.starts_with("--")) {
            return Ok(());
        }
        let path = Self::path()
            .ok_or_else(|| std::io::Error::other("HOME"))?
            .with_file_name("lights-v1.json");
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&self.lights.profiles)?)?;
        std::fs::rename(tmp, path)
    }
}
impl State {
    pub fn navigate(&mut self, n: usize) {
        if !matches!(self.phase, Phase::Idle | Phase::Loading | Phase::Draft(..)) {
            return;
        }
        self.desktop.menu = 0;
        self.desktop.indicator_picker = false;
        self.battery_menu = false;
        self.choosing = false;
        self.desktop.selected = None;
        self.desktop.end_drag();
        self.desktop.test = false;
        self.desktop.clear_test();
        if n == self.desktop.page {
            return;
        }
        self.history.stop();
        self.history.confirm = None;
        self.history.retention = None;
        if self.monitor {
            self.toggle_panel(self.lab())
        }
        if matches!(n, 2 | 3) {
            // The armed reader also supplies the diagnostics between takes.
            self.connect();
            self.monitor = true;
            if let Some(panel) = self.sensors.as_mut() {
                panel.set_lab(n == 2);
                panel.reset_peak();
            }
        }
        self.desktop.page = n;
    }
    fn save_controls(&mut self) {
        self.standby = None;
        if self.desktop.save().is_err() {
            self.message = "Profil konnte nicht gespeichert werden".into()
        }
    }
    pub fn profile(&mut self, i: usize) {
        self.desktop.profile = i;
        self.desktop.selected = None;
        self.desktop.menu = 0;
        self.save_controls()
    }
    pub fn assign(&mut self, slot: usize, action: usize) {
        if self.desktop.page != 1 || action >= ACTIONS.len() || slot >= 3 {
            return;
        }
        let d = &mut self.desktop;
        let map = d.bindings.get_or_insert_with(defaults);
        d.previous = Some(*map);
        map[d.profile][d.gesture][slot] = action;
        d.selected = None;
        self.save_controls();
    }
    pub fn restore_controls(&mut self, reset: bool) {
        let d = &mut self.desktop;
        let map = d.bindings.get_or_insert_with(defaults);
        if reset {
            d.previous = Some(*map);
            map[d.profile] = defaults()[d.profile]
        } else if let Some(old) = d.previous.take() {
            *map = old
        }
        d.selected = None;
        self.save_controls();
    }
    pub fn tap(&mut self, key: &str) {
        let event = KeyEvent {
            key: if key == "esc" {
                Key::Escape
            } else {
                Key::Text(key.into())
            },
            mods: Default::default(),
        };
        if !self.held.contains(&event.key) {
            self.down(&event);
            self.held.retain(|k| k != &event.key)
        }
    }
    pub fn action(&mut self, index: usize, tx: &mut rune::Tx) {
        if self.desktop.page == 1 {
            if let Some(a) = self.desktop.selected {
                self.assign(index, a);
                return;
            }
            self.desktop.test = true;
            self.desktop.preview(index, self.desktop.gesture);
            return;
        }
        if self.desktop.page != 0 {
            return;
        }
        let a = self.desktop.keys()[index];
        self.local_action(a, tx)
    }

    fn local_action(&mut self, a: usize, tx: &mut rune::Tx) {
        if a == CONTINUOUS {
            self.toggle_continuous();
            return;
        }
        if a == 5 && matches!(self.phase, Phase::Usb(..)) {
            self.stop_usb();
            return;
        }
        if !matches!(self.phase, Phase::Idle | Phase::Draft(..)) {
            return;
        }
        if a == 9 || a == 10 {
            self.profile((self.desktop.profile + if a == 9 { 1 } else { 4 }) % 5);
            return;
        }
        if a == 5 {
            self.desktop.select_draft = false;
            if self.message == "Alles markiert" {
                self.message.clear();
            }
            self.desktop.menu = 0;
            self.choosing = false;
            return;
        }
        if self.raw || self.attachment.is_some() {
            return;
        }
        let selected = std::mem::take(&mut self.desktop.select_draft);
        if selected && self.message == "Alles markiert" {
            self.message.clear();
        }
        match a {
            0 => {
                if matches!(self.phase, Phase::Draft(..)) && !self.sessions.is_empty() {
                    self.tap("d")
                } else {
                    self.message = "Zum Senden zuerst ein Ziel und ein Diktat wählen".into()
                }
            }
            1 => {
                if let Phase::Draft(_, body) = &mut self.phase
                    && let Some(previous) = self.desktop.undo.take()
                {
                    if previous.is_empty() {
                        self.tap("esc")
                    } else {
                        *body = previous
                    }
                }
            }
            2 if !self.desktop.last.is_empty() => {
                if let Phase::Draft(_, body) = &mut self.phase {
                    self.desktop.undo = Some(body.clone());
                    if selected {
                        body.clear();
                    }
                    if !body.is_empty() && !body.ends_with(char::is_whitespace) {
                        body.push(' ')
                    }
                    body.push_str(&self.desktop.last);
                } else {
                    self.desktop.undo = Some(String::new());
                    self.phase = Phase::Draft(
                        self.sessions
                            .get(self.index)
                            .cloned()
                            .unwrap_or_else(Target::preview),
                        self.desktop.last.clone(),
                    );
                }
            }
            2 => self.message = "Noch kein Transkript".into(),
            3 | 4 | 7 => {
                if let Phase::Draft(_, body) = &mut self.phase {
                    self.desktop.undo = Some(body.clone());
                    if selected {
                        body.clear();
                    }
                    body.push(match a {
                        3 => '\n',
                        4 => '\t',
                        _ => ' ',
                    })
                }
            }
            8 => {
                if let Phase::Draft(_, body) = &self.phase {
                    tx.copy(body.clone())
                } else if !self.desktop.last.is_empty() {
                    tx.copy(self.desktop.last.clone())
                }
            }
            6 => {
                if matches!(self.phase, Phase::Draft(..)) {
                    self.desktop.select_draft = true;
                    self.message = "Alles markiert".into()
                }
            }
            _ => {}
        }
    }

    pub fn toggle_continuous(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        if self.background.suspended() {
            return;
        }
        if matches!(self.phase, Phase::Usb(..)) {
            let mode = self.transport.load(Relaxed);
            self.transport.store(if mode == 0 { 1 } else { 2 }, Relaxed);
        } else if self.standby.as_ref().is_some_and(|s| s.ready) {
            self.transport.store(1, Relaxed);
        } else {
            self.message = "USB nicht bereit".into();
        }
    }

    pub fn side_buttons(&mut self, tx: &mut rune::Tx, now: Instant) -> bool {
        let external = self.background.external();
        let test = self.desktop.page == 1 && self.desktop.test && !self.background.hidden;
        let recording = matches!(self.phase, Phase::Usb(..));
        let twin = if recording {
            self.capture_twin
        } else {
            self.sensors.as_ref().and_then(monitor::Panel::twin)
        };
        let d = &mut self.desktop;
        let scope = (external, test, recording, d.profile);
        if self.background.suspended()
            || twin.is_none()
            || !matches!(self.phase, Phase::Idle | Phase::Draft(..) | Phase::Usb(..))
        {
            d.scope = None;
            d.targets = Default::default();
            return false;
        }
        if d.scope != Some(scope) {
            d.scope = Some(scope);
            d.armed = [false; 3];
            d.targets = Default::default();
            d.presses = [None; 3];
            d.taps = [None; 3];
        }
        let mut t = twin.unwrap();
        if !test {
            t.grip = if recording { 1. } else { 0. };
        }
        for (i, pressed) in t.buttons.iter_mut().enumerate() {
            if !*pressed {
                d.armed[i] = true;
            }
            if !d.armed[i] {
                *pressed = false;
            }
            if !test && external && *pressed && d.presses[i].is_none() && d.taps[i].is_none() {
                d.targets[i] = background::Field::button_target().ok();
            }
        }
        let double_stop = recording && self.continuous_double;
        if double_stop {
            t.grip = 0.;
        }
        let gestures = d.gestures(t, now);
        for (slot, g) in gestures.into_iter().enumerate() {
            let Some(g) = g else { continue };
            if test {
                self.desktop.preview(slot, g);
                return true;
            }
            let mut action = self.desktop.mapping(if recording { 3 } else { g }, slot);
            if double_stop && self.continuous_slot == Some(slot) && g != 1 {
                continue;
            }
            if recording
                && self.transport.load(std::sync::atomic::Ordering::Relaxed) == 1
                && self.continuous_slot == Some(slot)
            {
                action = CONTINUOUS;
            }
            if action == CONTINUOUS {
                let already_latched = recording
                    && self.continuous_slot.is_none()
                    && self.transport.load(std::sync::atomic::Ordering::Relaxed) == 1;
                self.continuous_slot = Some(slot);
                self.continuous_double = g == 1;
                if !already_latched {
                    self.toggle_continuous();
                }
            } else if !external && self.desktop.page != 0 && !(action == 5 && recording) {
                continue;
            } else if matches!(action, 9 | 10) {
                self.profile((self.desktop.profile + if action == 9 { 1 } else { 4 }) % 5);
            } else if action == 5 && recording {
                self.stop_usb();
            } else if action != 11 && external {
                let target = self.desktop.targets[slot].take();
                self.background.button(action, target, &self.desktop);
            } else if !external {
                self.local_action(action, tx);
            }
            return true;
        }
        false
    }
}
