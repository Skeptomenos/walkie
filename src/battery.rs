use std::path::PathBuf;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Unknown,
    Alkaline,
    Nimh,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Unknown, Self::Alkaline, Self::Nimh];
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Unbekannt",
            Self::Alkaline => "Alkaline",
            Self::Nimh => "NiMH",
        }
    }

    fn path() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("HOME")?)
                .join("Library/Application Support/Walkie/battery-type"),
        )
    }
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|name| Self::ALL.into_iter().find(|k| k.name() == name))
            .unwrap_or_default()
    }
    pub fn save(self) -> std::io::Result<()> {
        if cfg!(test) {
            return Ok(());
        }
        let path = Self::path().ok_or_else(|| std::io::Error::other("HOME"))?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, self.name())
    }

    // Provisional open-circuit bands for two cells, not a capacity measurement.
    pub fn bars(self, mv: u16) -> Option<u8> {
        let limits = match self {
            Self::Unknown => return None,
            Self::Alkaline => [2100, 2300, 2500, 2800],
            Self::Nimh => [2000, 2200, 2400, 2600],
        };
        Some(limits.partition_point(|&v| mv >= v) as u8)
    }
}

#[derive(Default)]
pub(super) struct Gauge {
    samples: [u16; 3],
    count: usize,
    pub mv: Option<u16>,
    pub critical: bool,
}

impl Gauge {
    pub fn update(&mut self, mv: u16, kind: Kind) {
        if !(500..=3600).contains(&mv) {
            *self = Self::default();
            return;
        }
        self.samples.rotate_left(1);
        self.samples[2] = mv;
        self.count = (self.count + 1).min(3);
        let mut sorted = self.samples;
        sorted.sort_unstable();
        let value = if self.count < 3 { mv } else { sorted[1] };
        self.mv = Some(((value + 5) / 10) * 10);
        self.check(kind);
    }
    pub fn check(&mut self, kind: Kind) {
        let limit = if kind == Kind::Alkaline { 2100 } else { 2000 };
        if self.count == 3 && self.samples.iter().all(|&v| v < limit) {
            self.critical = true;
        } else if self.samples.iter().all(|&v| v >= limit + 100) {
            self.critical = false;
        }
    }
}

#[test]
fn estimate_and_warning() {
    assert_eq!(Kind::Unknown.bars(2680), None);
    assert_eq!(Kind::Alkaline.bars(2680), Some(3));
    assert_eq!(Kind::Nimh.bars(2680), Some(4));
    let mut gauge = Gauge::default();
    for (mv, expected) in [
        (0, false),
        (1900, false),
        (1900, false),
        (2050, true),
        (2100, true),
        (2250, true),
        (2250, true),
        (2250, false),
        (0, false),
    ] {
        gauge.update(mv, Kind::Alkaline);
        assert_eq!(gauge.critical, expected);
    }
    assert_eq!(gauge.mv, None);
}
