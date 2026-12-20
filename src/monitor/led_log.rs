//! Device observations around a take. The stream itself uses sample offsets
//! in the main JSON. Keep the delivery result separate from the Hex result.
use serde_json::{Value, json};
use std::{
    fs::File,
    io::Write,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Journal {
    last: Option<Value>,
    pending: Option<Vec<Value>>,
    tail: Option<(File, Instant)>,
}

fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

// PWM slice compare pairs, in the same order as the reader's pwm_mask().
pub(super) fn observation(signal: u32, response: &str) -> Value {
    let [mask, level, event, _] = signal.to_le_bytes();
    let pwm = response.lines().find_map(|line| {
        let pairs = serde_json::from_str::<[[u16; 2]; 5]>(line.strip_prefix("P: ")?).ok()?;
        Some(pairs)
    });
    json!({"unix_ms":timestamp(),"phase":crate::lights::EVENTS[event as usize],
        "manual":level!=0,"fx_command":mask&15,"sam_command":mask>>4,
        "brightness_pct":level*25,
        "pwm_4096":pwm.map(|p|json!({"fx":[null,p[4][0],p[1][0],p[0][1]],"sam":[p[0][0],p[3][0],p[2][0],p[2][1]]}))})
}
impl Journal {
    pub(super) fn start(&mut self, debug: bool) {
        self.tail = None;
        self.pending = debug.then(|| {
            let mut rows: Vec<_> = self.last.take().into_iter().collect();
            rows.push(json!({"unix_ms":timestamp(),"phase":"stream_start"}));
            rows
        });
    }
    pub(super) fn observe(&mut self, row: Value) {
        self.last = Some(row.clone());
        if let Some(rows) = &mut self.pending {
            if rows.len() < 512 {
                rows.push(row);
            }
        } else if let Some((file, end)) = &mut self.tail
            && (Instant::now() >= *end || writeln!(file, "{row}").is_err())
        {
            self.tail = None;
        }
    }
    pub(super) fn finish(
        &mut self,
        mut file: File,
        outcome: &str,
        diagnostics: &[Value],
    ) -> std::io::Result<()> {
        for row in self.pending.take().unwrap_or_default() {
            writeln!(file, "{row}")?;
        }
        writeln!(
            file,
            "{}",
            json!({"unix_ms":timestamp(),"phase":"delivery","outcome":outcome,"routing":diagnostics})
        )?;
        self.tail = Some((file, Instant::now() + Duration::from_secs(2)));
        Ok(())
    }
}

#[test]
fn pwm_readback_is_independent_of_requested_mask() {
    let row = observation(
        u32::from_le_bytes([0x13, 2, 3, 1]),
        "P: [[0,0],[0,0],[0,0],[0,0],[2048,0]]",
    );
    assert_eq!(row["fx_command"], 3);
    assert_eq!(row["sam_command"], 1);
    assert_eq!(row["pwm_4096"]["fx"], json!([null, 2048, 0, 0]));
    assert_eq!(row["pwm_4096"]["sam"], json!([0, 0, 0, 0]));
    assert!(observation(0, "")["pwm_4096"].is_null());
}
