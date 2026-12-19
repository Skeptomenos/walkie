//! Offline meter: feed binary packets on stdin. No device access or audio storage.
//! Wire format: https://github.com/danilosierrac/fx-usb/blob/f47d9629f1004a41867a15d8c921028d591b6bc8/docs/how-it-works.md
use std::io::{self, Read};

#[derive(Default, Debug)]
struct Meter {
    blocks: u64,
    gaps: u64,
    missing_by_time: u64,
    previous_us: Option<u32>,
    next: Option<u16>,
    peak: u16,
    status: u64,
    buttons_seen: u8,
    max_grip: u8,
}

fn measure(mut input: impl Read) -> io::Result<Meter> {
    let mut m = Meter::default();
    let mut tag = [0; 4];
    while input.read(&mut tag[..1])? != 0 {
        input.read_exact(&mut tag[1..])?;
        match &tag {
            b"FXP4" => {
                let mut header = [0; 8];
                input.read_exact(&mut header)?;
                let seq = u16::from_le_bytes([header[4], header[5]]);
                let count = header[6];
                if !(1..=8).contains(&count) || header[7] != 0 {
                    return Err(io::Error::other("invalid audio header"));
                }
                if m.next.is_some_and(|expected| expected != seq) {
                    m.gaps += 1;
                }
                m.next = Some(seq.wrapping_add(count.into()));
                let first = u32::from_le_bytes(header[..4].try_into().unwrap());
                for index in 0..count {
                    let mut block = [0; 66];
                    input.read_exact(&mut block)?;
                    let low = u16::from_le_bytes([block[0], block[1]]);
                    let stamp = if index == 0 {
                        if first as u16 != low {
                            return Err(io::Error::other("inconsistent timestamp"));
                        }
                        first
                    } else {
                        first.wrapping_add(u32::from(low.wrapping_sub(first as u16)))
                    };
                    if let Some(last) = m.previous_us.replace(stamp) {
                        // 32 frames at 56,250 Hz = 5120/9 µs. A device-side
                        // overrun can leave the transmitted sequence contiguous.
                        let elapsed = stamp.wrapping_sub(last);
                        if elapsed == 0 || elapsed > i32::MAX as u32 {
                            return Err(io::Error::other("non-monotonic audio clock"));
                        }
                        let periods = (u64::from(elapsed) * 9 + 2560) / 5120;
                        m.missing_by_time += periods.saturating_sub(1);
                    }
                    for pair in block[2..].as_chunks::<2>().0 {
                        m.peak = m
                            .peak
                            .max(i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs());
                    }
                    m.blocks += 1;
                }
            }
            b"FXS1" => {
                let mut state = [0; 12];
                input.read_exact(&mut state)?;
                m.status += 1;
                m.buttons_seen |= state[2] & 7;
                m.max_grip = m.max_grip.max(state[3]);
            }
            _ => return Err(io::Error::other("unexpected packet boundary")),
        }
    }
    Ok(m)
}

fn main() -> io::Result<()> {
    println!("{:?}", measure(io::stdin().lock())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(seq: u16, stamp: u32) -> Vec<u8> {
        let mut packet = vec![0; 78];
        packet[..4].copy_from_slice(b"FXP4");
        packet[4..8].copy_from_slice(&stamp.to_le_bytes());
        packet[12..14].copy_from_slice(&(stamp as u16).to_le_bytes());
        packet[8..10].copy_from_slice(&seq.to_le_bytes());
        packet[10] = 1;
        packet[76..].copy_from_slice(&i16::MIN.to_le_bytes());
        packet
    }

    #[test]
    fn interleaved_stream_wrap_and_gap() {
        let mut stream = audio(u16::MAX, u32::MAX - 568);
        stream.extend_from_slice(b"FXS1\xff\x00\x04\xab\0\0\0\0\0\0\0\0");
        stream.extend(audio(0, 0));
        stream.extend(audio(2, 1138));
        let m = measure(&stream[..]).unwrap();
        assert_eq!((m.blocks, m.gaps, m.peak), (3, 1, 32768));
        assert_eq!(m.missing_by_time, 1);
        assert_eq!((m.status, m.buttons_seen, m.max_grip), (1, 4, 171));
    }

    #[test]
    fn rejects_damage() {
        let mut packet = audio(0, 0);
        assert!(measure(&packet[..77]).is_err());
        packet[10] = 9;
        assert!(measure(&packet[..]).is_err());
    }

    #[test]
    fn detects_missing_capture_even_with_contiguous_sequence() {
        let mut packet = audio(0, 65000);
        packet[10] = 2;
        packet.extend_from_slice(&audio(1, 66138)[12..]);
        packet.extend(audio(2, 66707));
        let m = measure(&packet[..]).unwrap();
        assert_eq!((m.blocks, m.gaps, m.missing_by_time), (3, 0, 1));
    }
}
