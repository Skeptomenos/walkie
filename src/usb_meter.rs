//! Walkie lab wire protocol: one 16-byte header and four time-stamped PCM blocks.
//! Samples are consumed here and never written to disk.
use std::io;

pub const PACKET: usize = 288;
pub const RATE: u32 = 56_250;

#[derive(Default, Debug)]
pub struct Meter {
    pub packets: u32,
    pub sequence_errors: u32,
    pub timing_errors: u32,
    pub missing_blocks: u64,
    // (sample offset in original PCM, estimated missing blocks, timestamp delta in µs)
    pub gaps: Vec<(u64, u64, u32)>,
    pub clipped: u64,
    pub peak: u16,
    pub window_peak: u16,
    pub max_grip: u8,
    pub buttons: u8,
    pub trim: u16,
    previous: Option<u32>,
    power: u64,
}

impl Meter {
    pub fn seconds(&self) -> f64 {
        f64::from(self.packets) * 128. / f64::from(RATE)
    }

    pub fn rms_db(&self) -> Option<f64> {
        (self.power != 0).then(|| {
            10. * (self.power as f64 / (f64::from(self.packets) * 128. * 32768_f64.powi(2))).log10()
        })
    }

    pub fn push(&mut self, packet: &[u8; PACKET]) -> io::Result<()> {
        let trim = u16::from_le_bytes([packet[8], packet[9]]);
        if &packet[..4] != b"WL01"
            || trim > 4095
            || packet[11] > 7
            || packet[12] > 4
            // Low nibble: sample slot. High nibble: manual white LED mask.
            || packet[13] & 15 > 3
            || (packet[13] > 3 && packet[15] & 128 == 0)
            || packet[15] & 0x70 != 0
        {
            return Err(io::Error::other("invalid Walkie packet"));
        }
        let sequence = u32::from_le_bytes(packet[4..8].try_into().unwrap());
        self.sequence_errors += u32::from(sequence != self.packets);
        self.max_grip = self.max_grip.max(packet[10]);
        self.buttons |= packet[11];
        self.trim = trim;
        for (index, block) in packet[16..].as_chunks::<68>().0.iter().enumerate() {
            let stamp = u32::from_le_bytes(block[..4].try_into().unwrap());
            if let Some(previous) = self.previous.replace(stamp) {
                let delta = stamp.wrapping_sub(previous);
                // One block = 32/56250 seconds. Transport order alone cannot
                // detect a reader that fell a full buffer behind the device.
                if !(285..=853).contains(&delta) {
                    self.timing_errors += 1;
                    let lost = if delta < i32::MAX as u32 {
                        ((u64::from(delta) * 9 + 2560) / 5120).saturating_sub(1)
                    } else {
                        0
                    };
                    self.missing_blocks += lost;
                    if self.gaps.len() < 256 {
                        self.gaps.push((
                            u64::from(self.packets) * 128 + index as u64 * 32,
                            lost,
                            delta,
                        ));
                    }
                }
            }
            for pair in block[4..].as_chunks::<2>().0 {
                let amplitude = i16::from_le_bytes(*pair).unsigned_abs();
                self.peak = self.peak.max(amplitude);
                self.window_peak = self.window_peak.max(amplitude);
                self.clipped += u64::from(amplitude >= 32767);
                self.power += u64::from(amplitude).pow(2);
            }
        }
        self.packets += 1;
        Ok(())
    }
}

#[cfg(test)]
fn measure(mut reader: impl io::Read, count: u32) -> io::Result<Meter> {
    let mut meter = Meter::default();
    let mut packet = [0; PACKET];
    for _ in 0..count {
        reader.read_exact(&mut packet)?;
        meter.push(&packet)?;
    }
    Ok(meter)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(seq: u32, start: u32) -> [u8; PACKET] {
        let mut p = [0; PACKET];
        p[..4].copy_from_slice(b"WL01");
        p[4..8].copy_from_slice(&seq.to_le_bytes());
        p[8..10].copy_from_slice(&2200_u16.to_le_bytes());
        p[10] = 170;
        p[11] = 4;
        for i in 0..4 {
            let j = 16 + i * 68;
            p[j..j + 4].copy_from_slice(&start.wrapping_add(i as u32 * 569).to_le_bytes());
            p[j + 4..j + 6].copy_from_slice(&i16::MIN.to_le_bytes());
        }
        p
    }
    #[test]
    fn ring_gap_offset_is_relative_to_original_audio() {
        let mut m = Meter::default();
        m.push(&fixture(0, 0)).unwrap();
        m.push(&fixture(1, 2276 + 9102)).unwrap();
        m.push(&fixture(2, 4552 + 18204)).unwrap();
        assert_eq!(m.gaps, [(128, 16, 9671), (256, 16, 9671)]);
        assert_eq!(m.sequence_errors, 0);
    }
    #[test]
    fn white_lights_do_not_change_the_sample_slot() {
        let mut p = fixture(0, 0);
        p[13] = 0xf3;
        p[14] = 0xfe;
        assert!(Meter::default().push(&p).is_err());
        p[15] = 0x8f;
        assert!(Meter::default().push(&p).is_ok());
        p[13] = 0xf4;
        assert!(Meter::default().push(&p).is_err());
    }
    #[test]
    fn clearing_window_keeps_take_peak() {
        let mut meter = Meter::default();
        meter.push(&fixture(0, 0)).unwrap();
        assert_eq!(std::mem::take(&mut meter.window_peak), 32768);
        let mut quiet = fixture(1, 2276);
        for block in quiet[16..].as_chunks_mut::<68>().0 {
            block[4..].fill(0);
        }
        meter.push(&quiet).unwrap();
        assert_eq!(
            (meter.window_peak, meter.peak, meter.clipped),
            (0, 32768, 4)
        );
    }
    #[test]
    fn wraps_clock_and_measures_pcm() {
        let bytes = [fixture(0, u32::MAX - 2275), fixture(1, 0)].concat();
        let m = measure(&bytes[..], 2).unwrap();
        assert_eq!(
            (m.timing_errors, m.sequence_errors, m.clipped, m.peak),
            (0, 0, 8, 32768)
        );
        assert_eq!((m.trim, m.buttons, m.max_grip), (2200, 4, 170));
        assert!((m.rms_db().unwrap() + 15.0515).abs() < 0.001);
    }
    #[test]
    fn detects_missing_and_truncated_data() {
        let bytes = [fixture(0, 0), fixture(2, 2845)].concat();
        let m = measure(&bytes[..], 2).unwrap();
        assert_eq!((m.sequence_errors, m.missing_blocks), (1, 1));
        assert!(measure(&bytes[..bytes.len() - 1], 2).is_err());
    }
}
