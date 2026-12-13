//! Types text into the focused window through `wtype`, which uses the Wayland
//! virtual-keyboard protocol: no clipboard is touched and no root access is needed.

use std::{
    io::{self, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// `wtype` creates a new virtual keyboard each run, and the focused app must
/// load its key map before the first key arrives, or that key is lost (seen
/// with GTK 4 apps). Pausing 30 ms first fixed it; see LEARNINGS.md.
const ARGS: [&str; 3] = ["-s", "30", "-"];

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
        .args(ARGS)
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

#[cfg(test)]
mod tests {
    use super::ARGS;

    #[test]
    fn waits_for_the_key_map_then_reads_text_from_stdin() {
        assert_eq!(ARGS[..2], ["-s", "30"]);
        assert_eq!(ARGS.last(), Some(&"-"));
    }
}
