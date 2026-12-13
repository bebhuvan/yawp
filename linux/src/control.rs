//! The control socket: hotkeys run `yawp start` and friends, which pass one
//! command to the running app and print its one-line reply.

use std::{
    fmt,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Begin recording (hold-to-talk: bound to key press).
    Start,
    /// Stop, transcribe and type (hold-to-talk: bound to key release).
    Stop,
    /// Start if idle, otherwise stop (one key, press twice).
    Toggle,
    /// Stop and throw the recording away.
    Cancel,
    /// Start a note if idle, otherwise stop; a note is kept in history and
    /// never typed (the window's record button).
    Note,
    /// Open the window (what running `yawp` alone does when the app is already running).
    Show,
}

impl Command {
    pub const ALL: [Self; 6] = [
        Self::Start,
        Self::Stop,
        Self::Toggle,
        Self::Cancel,
        Self::Note,
        Self::Show,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Toggle => "toggle",
            Self::Cancel => "cancel",
            Self::Note => "note",
            Self::Show => "show",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == word)
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The longest line either side accepts; every command and reply is far shorter.
const MAX_LINE: u64 = 256;

/// How long a client waits for the daemon. `stop` waits for the last phrase to
/// be decoded and typed, which takes well under a second; this only catches a stuck daemon.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Reads one newline-terminated line of at most `MAX_LINE` bytes. A line cut
/// off by a closed connection or the size cap is an error, never a short success.
pub fn read_line(source: impl Read) -> io::Result<String> {
    let mut line = String::new();
    BufReader::new(source.take(MAX_LINE)).read_line(&mut line)?;
    line.strip_suffix('\n').map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            if line.is_empty() {
                "connection closed before a complete line"
            } else {
                "line too long or cut off"
            },
        )
    })
}

/// Sends one command and returns the daemon's reply, or its error as `Err`.
pub fn send(command: Command) -> io::Result<String> {
    let path = paths::socket()?;
    let mut stream = UnixStream::connect(&path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("yawp is not running ({}: {e})", path.display()),
        )
    })?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
    writeln!(stream, "{command}")?;
    let reply = read_line(&stream)?;
    match reply.strip_prefix("error: ") {
        Some(message) => Err(io::Error::other(message.to_owned())),
        None => Ok(reply),
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::{Command, MAX_LINE, read_line};

    #[test]
    fn every_command_parses_back_from_its_name() {
        for command in Command::ALL {
            assert_eq!(Command::parse(command.name()), Some(command));
        }
    }

    #[test]
    fn unknown_words_are_refused() {
        assert_eq!(Command::parse("START"), None);
        assert_eq!(Command::parse(""), None);
    }

    #[test]
    fn reads_one_complete_line() {
        assert_eq!(read_line(&b"stop\nmore"[..]).ok().as_deref(), Some("stop"));
    }

    #[test]
    fn a_closed_connection_is_an_error_not_an_empty_reply() {
        let error = read_line(&b""[..]).err().map(|e| e.kind());
        assert_eq!(error, Some(ErrorKind::InvalidData));
    }

    #[test]
    fn cut_off_and_oversized_lines_are_refused() {
        assert!(read_line(&b"sto"[..]).is_err());
        let endless = vec![b'x'; usize::try_from(MAX_LINE).unwrap_or(usize::MAX) * 4];
        assert!(read_line(&endless[..]).is_err());
    }
}
