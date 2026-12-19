use std::{
    io::{self, Read},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

// Keep the child handle here so a blocked pipe cannot prevent cancellation.
pub fn bounded<T: Send + 'static>(
    child: &mut Child,
    timeout: Duration,
    job: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (tx, rx) = mpsc::channel();
    let result = std::thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(job());
        })
        .and_then(|_| {
            rx.recv_timeout(timeout)
                .map_err(|e| match e {
                    mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut.into(),
                    mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe.into(),
                })
                .and_then(|result| result)
        });
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub fn run(command: &mut Command, seconds: u64) -> io::Result<Output> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    finish(child, Duration::from_secs(seconds))
}

pub fn finish(mut child: Child, timeout: Duration) -> io::Result<Output> {
    let start = Instant::now();
    let pipe = child.stdout.take();
    let stdout = bounded(&mut child, timeout, move || {
        let mut bytes = Vec::new();
        const MAX: u64 = 8 * 1024 * 1024;
        if let Some(pipe) = pipe {
            pipe.take(MAX + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(bytes)
    })?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Output {
                    status,
                    stdout,
                    stderr: Vec::new(),
                });
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(5)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(other
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeout_with_open_or_closed_stdout() {
        for output in [Stdio::piped(), Stdio::null()] {
            let child = Command::new("/bin/sleep")
                .arg("3")
                .stdout(output)
                .spawn()
                .unwrap();
            let start = Instant::now();
            assert_eq!(
                finish(child, Duration::from_millis(50)).unwrap_err().kind(),
                io::ErrorKind::TimedOut
            );
            assert!(start.elapsed() < Duration::from_secs(2));
        }
    }
    #[test]
    fn drains_more_than_a_pipe_before_waiting() {
        let out = run(
            Command::new("/usr/bin/head").args(["-c", "262144", "/dev/zero"]),
            3,
        )
        .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 262144);
    }
}
