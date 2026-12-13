//! Types text into the focused window through `wtype`, which uses the Wayland
//! virtual-keyboard protocol: no clipboard is touched and no root access is needed.

use std::{
    io::{self, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Typing even a long dictation takes well under a second; past this, `wtype`
/// is stuck (no compositor, say) and is stopped so the daemon can carry on.
const TIMEOUT: Duration = Duration::from_secs(10);

pub fn type_text(text: &str) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    // The text goes through stdin, not the command line: other local users can
    // read any process's arguments in /proc, and arguments are limited in size.
    let mut child = Command::new("wtype")
        .arg("-")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run wtype: {e}")))?;
    let written = match child.stdin.take() {
        Some(mut stdin) => stdin.write_all(text.as_bytes()),
        None => Err(io::Error::other("wtype has no stdin")),
    };

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::other("wtype did not finish within 10 s"));
        }
        thread::sleep(Duration::from_millis(1));
    };
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("wtype failed ({status})")))
    }
}
