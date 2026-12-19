//! Read a fixed count of WL01 packets from stdin. Never write PCM to disk.
#[path = "../src/usb_meter.rs"]
mod usb_meter;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count = std::env::args()
        .nth(1)
        .ok_or("packet count required")?
        .parse::<u32>()?;
    if !(1..=26367).contains(&count) {
        return Err("select 1 to 26367 packets".into());
    }
    use std::io::Read;
    let mut m = usb_meter::Meter::default();
    let mut input = std::io::stdin().lock();
    let mut packet = [0; usb_meter::PACKET];
    for _ in 0..count {
        input.read_exact(&mut packet)?;
        m.push(&packet)?;
    }
    println!(
        "{:.3}s, {} packets, {} sequence errors, {} clock anomalies, {} estimated missing blocks, peak {}, RMS {:?} dBFS, {} clipped, grip {}, buttons {}, trim {}",
        m.seconds(),
        m.packets,
        m.sequence_errors,
        m.timing_errors,
        m.missing_blocks,
        m.peak,
        m.rms_db(),
        m.clipped,
        m.max_grip,
        m.buttons,
        m.trim
    );
    if m.sequence_errors > 0 || m.timing_errors > 0 {
        return Err("discontinuous stream".into());
    }
    Ok(())
}
