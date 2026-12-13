//! Puts text into the focused window. The default pastes it: the text goes on
//! the clipboard (and the primary selection), Shift+Insert is pressed, and what
//! was there before is put back. Pasting is one key, so it is instant for long
//! dictations, and it cannot lose letters. Without `wl-clipboard` the text is
//! typed key by key with `wtype` instead. See DECISIONS.md D30.

use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// `wtype` creates a new virtual keyboard each run, and the focused app must
/// load its key map before the first key arrives, or that key is lost (seen
/// with GTK 4 apps). Pausing 30 ms first fixed it; see LEARNINGS.md.
const TYPE_ARGS: [&str; 3] = ["-s", "30", "-"];

/// Shift+Insert pastes in GTK, Qt, browsers and Electron apps, and in
/// terminals, where it pastes the primary selection; both are set.
const PASTE_ARGS: [&str; 8] = ["-s", "30", "-M", "shift", "-k", "Insert", "-m", "shift"];

/// How long the focused app has to read the clipboard before it is restored.
/// Apps read it as soon as the key arrives; this leaves room for slow ones.
const SETTLE: Duration = Duration::from_millis(250);

/// Typing even a long dictation takes well under a second; past this, a tool
/// is stuck (no compositor, say) and is stopped so the daemon can carry on.
const TIMEOUT: Duration = Duration::from_secs(10);

/// A selection larger than this (a big image, say) is not saved and restored.
const MAX_SAVED: u64 = 32 * 1024 * 1024;

/// The two selections Wayland has: the clipboard, and the primary selection
/// (what terminals paste with Shift+Insert).
const SELECTIONS: [Selection; 2] = [Selection::Clipboard, Selection::Primary];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    Clipboard,
    Primary,
}

impl Selection {
    fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Clipboard => &[],
            Self::Primary => &["--primary"],
        }
    }
}

/// What a selection held before the paste, to put back afterwards.
struct Saved {
    mime: String,
    bytes: Vec<u8>,
}

pub fn type_text(text: &str) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    if run_quietly("wl-copy", &["--version"]).is_err() {
        return feed("wtype", &TYPE_ARGS, text.as_bytes());
    }
    paste(text)
}

fn paste(text: &str) -> io::Result<()> {
    let saved = SELECTIONS.map(save);
    for selection in SELECTIONS {
        let mut args = vec!["--type", "text/plain;charset=utf-8"];
        args.extend(selection.flags());
        feed("wl-copy", &args, text.as_bytes())?;
    }
    let pressed = feed("wtype", &PASTE_ARGS, b"");
    thread::sleep(SETTLE);
    // Restore even when the key could not be pressed: the clipboard is the
    // user's, and the text is already in history.
    for (selection, saved) in SELECTIONS.into_iter().zip(saved) {
        if let Err(e) = restore(selection, saved) {
            eprintln!("yawp: could not restore the clipboard: {e}");
        }
    }
    pressed
}

/// What a selection holds now, if anything worth keeping.
fn save(selection: Selection) -> Option<Saved> {
    let mut args = vec!["--list-types"];
    args.extend(selection.flags());
    let types = output("wl-paste", &args).ok()?;
    let mime = preferred(&String::from_utf8_lossy(&types))?.to_owned();
    let mut args = vec!["--no-newline", "--type", mime.as_str()];
    args.extend(selection.flags());
    let bytes = output("wl-paste", &args).ok()?;
    Some(Saved { mime, bytes })
}

fn restore(selection: Selection, saved: Option<Saved>) -> io::Result<()> {
    if let Some(saved) = saved {
        let mut args = vec!["--type", saved.mime.as_str()];
        args.extend(selection.flags());
        feed("wl-copy", &args, &saved.bytes)
    } else {
        let mut args = vec!["--clear"];
        args.extend(selection.flags());
        run_quietly("wl-copy", &args)
    }
}

/// Which of a selection's offered types to save: plain text when there is
/// one, otherwise the first real type. Apps also offer private markers (no
/// slash, or `chromium/…`) that are not content.
fn preferred(types: &str) -> Option<&str> {
    let types: Vec<&str> = types
        .lines()
        .map(str::trim)
        .filter(|t| t.contains('/') && !t.starts_with("chromium/"))
        .collect();
    ["text/plain;charset=utf-8", "text/plain"]
        .into_iter()
        .find(|wanted| types.contains(wanted))
        .or_else(|| types.first().copied())
}

/// Runs a tool with `input` on stdin (never on the command line: other local
/// users can read any process's arguments in /proc) and waits for it.
fn feed(tool: &str, args: &[&str], input: &[u8]) -> io::Result<()> {
    let mut child = spawn(tool, args, Stdio::piped(), Stdio::null())?;
    let written = match child.stdin.take() {
        Some(mut stdin) => stdin.write_all(input),
        None => Err(io::Error::other(format!("{tool} has no stdin"))),
    };
    finish(tool, &mut child)?;
    written
}

fn run_quietly(tool: &str, args: &[&str]) -> io::Result<()> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::null())?;
    finish(tool, &mut child)
}

fn output(tool: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::piped())?;
    let mut bytes = Vec::new();
    let read = match child.stdout.take() {
        Some(stdout) => stdout.take(MAX_SAVED + 1).read_to_end(&mut bytes),
        None => Err(io::Error::other(format!("{tool} has no stdout"))),
    };
    let too_large = bytes.len() as u64 > MAX_SAVED;
    if read.is_err() || too_large {
        child.kill()?;
        child.wait()?;
        read?;
        return Err(io::Error::other("selection too large to keep"));
    }
    finish(tool, &mut child)?;
    Ok(bytes)
}

fn spawn(tool: &str, args: &[&str], stdin: Stdio, stdout: Stdio) -> io::Result<Child> {
    Command::new(tool)
        .args(args)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run {tool}: {e}")))
}

/// Waits for a tool, stopping it if it hangs. `wl-copy` returns as soon as it
/// has handed the text to its own background server.
fn finish(tool: &str, child: &mut Child) -> io::Result<()> {
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::other(format!(
                "{tool} did not finish within 10 s"
            )));
        }
        thread::sleep(Duration::from_millis(1));
    };
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{tool} failed ({status})")))
    }
}

#[cfg(test)]
mod tests {
    use super::{PASTE_ARGS, TYPE_ARGS, preferred};

    #[test]
    fn typing_waits_for_the_key_map_then_reads_text_from_stdin() {
        assert_eq!(TYPE_ARGS[..2], ["-s", "30"]);
        assert_eq!(TYPE_ARGS.last(), Some(&"-"));
    }

    #[test]
    fn pasting_presses_shift_insert_and_types_no_text() {
        // Typing key by key lost letters on Hyprland (D30); the paste path
        // must send only the one key, never the text.
        assert_eq!(
            PASTE_ARGS,
            ["-s", "30", "-M", "shift", "-k", "Insert", "-m", "shift"]
        );
    }

    #[test]
    fn plain_text_is_saved_in_preference_to_other_types() {
        let offered = "chromium/x-internal-source-rfh-token\ntext/html\n\
                       text/plain;charset=utf-8\nUTF8_STRING\n";
        assert_eq!(preferred(offered), Some("text/plain;charset=utf-8"));
        assert_eq!(preferred("image/png\ntext/plain\n"), Some("text/plain"));
    }

    #[test]
    fn non_text_is_saved_as_its_first_real_type() {
        assert_eq!(
            preferred("SAVE_TARGETS\nimage/png\nimage/jpeg"),
            Some("image/png")
        );
        assert_eq!(preferred("TARGETS\nUTF8_STRING"), None);
        assert_eq!(preferred(""), None);
    }
}
