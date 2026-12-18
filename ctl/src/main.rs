//! Thin, zero-dependency control client for yawp hotkeys.
//!
//! Sends one command line to `$XDG_RUNTIME_DIR/yawp.sock` and prints the
//! daemon's one-line reply. Links only `libc` so compositor keybindings start
//! in under a millisecond instead of loading GTK and ONNX Runtime.

use std::{
    env,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

const COMMANDS: [&str; 7] = [
    "start",
    "stop",
    "toggle",
    "cancel",
    "note",
    "show",
    "paste-last",
];

const USAGE: &str = "\
yawp-ctl: fast hotkey client for yawp

  yawp-ctl start | stop | toggle | cancel | note | show | paste-last

Talks to the running yawp daemon over $XDG_RUNTIME_DIR/yawp.sock.
";

/// The longest reply line accepted; every daemon reply is far shorter.
const MAX_LINE: usize = 256;

/// How long to wait for the daemon (`stop` waits for the last phrase and paste).
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> = env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let result = match args {
        Ok(args) => run(&args),
        Err(bad) => Err(io::Error::other(format!(
            "argument is not valid UTF-8: {}",
            bad.to_string_lossy()
        ))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("yawp-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> io::Result<()> {
    let Some((first, rest)) = args.split_first() else {
        return Err(io::Error::other(format!("missing command\n\n{USAGE}")));
    };
    if matches!(first.as_str(), "help" | "--help" | "-h") && rest.is_empty() {
        write!(io::stdout().lock(), "{USAGE}")?;
        return Ok(());
    }
    let command = parse_command(first)
        .ok_or_else(|| io::Error::other(format!("unknown command '{first}'\n\n{USAGE}")))?;
    if !rest.is_empty() {
        return Err(io::Error::other(format!(
            "control commands take no arguments\n\n{USAGE}"
        )));
    }
    let reply = send(&socket_path()?, command, REPLY_TIMEOUT)?;
    writeln!(io::stdout().lock(), "{reply}")?;
    Ok(())
}

fn parse_command(word: &str) -> Option<&'static str> {
    COMMANDS.into_iter().find(|&c| c == word)
}

fn socket_path() -> io::Result<PathBuf> {
    socket_path_from(env::var_os("XDG_RUNTIME_DIR"))
}

fn socket_path_from(runtime_dir: Option<std::ffi::OsString>) -> io::Result<PathBuf> {
    let dir = runtime_dir
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set to an absolute path"))?;
    Ok(dir.join("yawp.sock"))
}

fn send(path: &Path, command: &str, timeout: Duration) -> io::Result<String> {
    let mut stream = UnixStream::connect(path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("yawp is not running ({}: {e})", path.display()),
        )
    })?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    writeln!(stream, "{command}")?;
    let reply = read_line_with_timeout(&stream, timeout)?;
    match reply.strip_prefix("error: ") {
        Some(message) => Err(io::Error::other(message.to_owned())),
        None => Ok(reply),
    }
}

fn read_line_with_timeout(stream: &UnixStream, timeout: Duration) -> io::Result<String> {
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::with_capacity(MAX_LINE);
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
        let max_read = MAX_LINE.saturating_sub(buf.len()).min(chunk.len());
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
        if buf.len() >= MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "line too long or cut off",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        fs,
        io::{self, BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        path::PathBuf,
        thread,
        time::Duration,
    };

    use super::{COMMANDS, parse_command, send, socket_path_from};

    #[test]
    fn parses_all_daemon_commands_and_rejects_invalid_ones() {
        for cmd in COMMANDS {
            assert_eq!(parse_command(cmd), Some(cmd));
        }
        assert_eq!(parse_command("START"), None);
        assert_eq!(parse_command(""), None);
        assert_eq!(parse_command("daemon"), None);
    }

    #[test]
    fn runtime_dir_must_be_set_and_absolute() {
        assert!(socket_path_from(None).is_err());
        assert!(socket_path_from(Some(OsString::from(""))).is_err());
        assert!(socket_path_from(Some(OsString::from("relative/dir"))).is_err());
        assert_eq!(
            socket_path_from(Some(OsString::from("/run/user/1000"))).ok(),
            Some(PathBuf::from("/run/user/1000/yawp.sock"))
        );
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

        let ok = send(&sock, "start", Duration::from_secs(2))?;
        assert_eq!(ok, "recording");

        let err = send(&sock, "stop", Duration::from_secs(2));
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
