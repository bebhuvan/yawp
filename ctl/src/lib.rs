//! The control socket: a shortcut runs `yawp-ctl start` (or `yawp start`), which
//! passes one command to the running app and prints its one-line reply. The app
//! uses this same code for its side of the socket.

use std::{
    env,
    ffi::OsString,
    fmt,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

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
    /// Paste the last completed dictation again into the focused window.
    PasteLast,
}

impl Command {
    pub const ALL: [Self; 7] = [
        Self::Start,
        Self::Stop,
        Self::Toggle,
        Self::Cancel,
        Self::Note,
        Self::Show,
        Self::PasteLast,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Toggle => "toggle",
            Self::Cancel => "cancel",
            Self::Note => "note",
            Self::Show => "show",
            Self::PasteLast => "paste-last",
        }
    }

    #[must_use]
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

/// Reads one newline-terminated line of at most `MAX_LINE` bytes from `stream`
/// within an overall wall-clock `timeout`. Unlike a bare `SO_RCVTIMEO`, a peer
/// trickling bytes slowly cannot keep resetting the deadline.
///
/// # Errors
/// When reading fails, times out, hits EOF early, or exceeds `MAX_LINE`.
pub fn read_line_with_timeout(stream: &UnixStream, timeout: Duration) -> io::Result<String> {
    let limit = usize::try_from(MAX_LINE).unwrap_or(256);
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::with_capacity(limit);
    let mut chunk = [0u8; 256];
    let mut reader = stream;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "timed out waiting for a complete line",
            ));
        }
        stream.set_read_timeout(Some(remaining))?;
        let max_read = limit.saturating_sub(buf.len()).min(chunk.len());
        if max_read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "line too long or cut off",
            ));
        }
        let n = match reader.read(&mut chunk[..max_read]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for a complete line",
                ));
            }
            Err(e) => return Err(e),
        };
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                if buf.is_empty() {
                    "connection closed before a complete line"
                } else {
                    "line too long or cut off"
                },
            ));
        }
        if let Some(pos) = chunk[..n].iter().position(|&b| b == b'\n') {
            buf.extend_from_slice(&chunk[..pos]);
            let line = std::str::from_utf8(&buf).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "stream did not contain valid UTF-8",
                )
            })?;
            return Ok(line.to_owned());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() >= limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "line too long or cut off",
            ));
        }
    }
}

/// Private to the user (mode 0700); there is deliberately no fallback to a
/// shared directory, where other users could reach the socket.
///
/// # Errors
/// When `$XDG_RUNTIME_DIR` is not set to an absolute path.
pub fn runtime_dir() -> io::Result<PathBuf> {
    runtime_dir_from(env::var_os("XDG_RUNTIME_DIR"))
}

fn runtime_dir_from(value: Option<OsString>) -> io::Result<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set to an absolute path"))
}

/// Where the running app listens.
///
/// # Errors
/// As [`runtime_dir`].
pub fn socket() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("yawp.sock"))
}

/// Sends one command and returns the app's reply, or its error as `Err`.
///
/// # Errors
/// When yawp is not running, does not answer in time, or refuses the command.
pub fn send(command: Command) -> io::Result<String> {
    send_to(&socket()?, command)
}

fn send_to(path: &Path, command: Command) -> io::Result<String> {
    let mut stream = UnixStream::connect(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("yawp is not running ({}: {e})", path.display()),
        )
    })?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
    writeln!(stream, "{command}")?;
    let reply = read_line_with_timeout(&stream, REPLY_TIMEOUT)?;
    match reply.strip_prefix("error: ") {
        Some(message) => Err(io::Error::other(message.to_owned())),
        None => Ok(reply),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{self, BufRead, BufReader, ErrorKind, Write},
        os::unix::net::{UnixListener, UnixStream},
        thread,
        time::{Duration, Instant},
    };

    use super::{Command, MAX_LINE, read_line_with_timeout, runtime_dir_from, send_to};

    /// What the real reader makes of a peer that sends `bytes` and hangs up.
    fn read_line(bytes: &[u8]) -> io::Result<String> {
        let (server, mut client) = UnixStream::pair()?;
        client.write_all(bytes)?;
        drop(client);
        read_line_with_timeout(&server, Duration::from_secs(2))
    }

    #[test]
    fn runtime_dir_must_be_set_and_absolute() {
        assert!(runtime_dir_from(None).is_err());
        assert!(runtime_dir_from(Some("".into())).is_err());
        assert!(runtime_dir_from(Some("relative/dir".into())).is_err());
        assert!(runtime_dir_from(Some("/run/user/1000".into())).is_ok());
    }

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
        assert_eq!(read_line(b"stop\nmore").ok().as_deref(), Some("stop"));
    }

    #[test]
    fn a_closed_connection_is_an_error_not_an_empty_reply() {
        let error = read_line(b"").err().map(|e| e.kind());
        assert_eq!(error, Some(ErrorKind::InvalidData));
    }

    #[test]
    fn cut_off_and_oversized_lines_are_refused() {
        assert!(read_line(b"sto").is_err());
        let endless = vec![b'x'; usize::try_from(MAX_LINE).unwrap_or(256) * 4];
        assert!(read_line(&endless).is_err());
    }

    #[test]
    fn timeout_enforces_overall_deadline_against_idle_and_slowloris_peers() -> std::io::Result<()> {
        // Idle half-open peer times out within overall deadline.
        let (server, _client_keepalive) = UnixStream::pair()?;
        let started = Instant::now();
        let Err(err) = read_line_with_timeout(&server, Duration::from_millis(80)) else {
            return Err(std::io::Error::other("expected timeout for idle peer"));
        };
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_millis(400));

        // Slowloris peer trickling 1 byte every 35 ms must still hit the 120 ms wall-clock cap.
        let (server, mut client) = UnixStream::pair()?;
        let writer = thread::spawn(move || {
            for _ in 0..10 {
                if client.write_all(b"x").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(35));
            }
        });
        let started = Instant::now();
        let Err(err) = read_line_with_timeout(&server, Duration::from_millis(120)) else {
            return Err(std::io::Error::other("expected timeout for slowloris peer"));
        };
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_millis(400));
        let _ = writer.join();

        // Fragmented valid command completing before deadline succeeds.
        let (server, mut client) = UnixStream::pair()?;
        let writer = thread::spawn(move || {
            let _ = client.write_all(b"can");
            thread::sleep(Duration::from_millis(15));
            let _ = client.write_all(b"cel\n");
        });
        let cmd = read_line_with_timeout(&server, Duration::from_millis(300))?;
        assert_eq!(cmd, "cancel");
        let _ = writer.join();
        Ok(())
    }

    #[test]
    fn round_trips_ok_and_error_replies_over_unix_socket() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-ctl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        let sock = dir.join("yawp.sock");
        let listener = UnixListener::bind(&sock)?;

        let server = thread::spawn(move || -> io::Result<()> {
            for (expected, reply) in [
                ("start\n", "recording\n"),
                ("stop\n", "error: not recording\n"),
            ] {
                let (mut conn, _) = listener.accept()?;
                let mut line = String::new();
                BufReader::new(&conn).read_line(&mut line)?;
                assert_eq!(line, expected);
                conn.write_all(reply.as_bytes())?;
            }
            Ok(())
        });

        let ok = send_to(&sock, Command::Start)?;
        assert_eq!(ok, "recording");

        let err = send_to(&sock, Command::Stop);
        assert!(
            matches!(err, Err(ref e) if e.to_string() == "not recording"),
            "unexpected reply: {err:?}"
        );

        server
            .join()
            .map_err(|_| io::Error::other("server thread panicked"))??;
        fs::remove_dir_all(&dir)
    }
}
