//! The client to bind to keys. It links only `libc`, so it starts at once,
//! where the `yawp` program first loads GTK and the speech engine.

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

use yawp_ctl::{Command, send};

const USAGE: &str = "\
yawp-ctl: fast hotkey client for yawp

  yawp-ctl start | stop | toggle | cancel | note | show | paste-last

Talks to the running yawp over $XDG_RUNTIME_DIR/yawp.sock.
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("yawp-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    match args {
        [word] if matches!(word.as_str(), "help" | "--help" | "-h") => write!(out, "{USAGE}"),
        [word] => {
            let command = Command::parse(word)
                .ok_or_else(|| io::Error::other(format!("unknown command '{word}'\n\n{USAGE}")))?;
            writeln!(out, "{}", send(command)?)
        }
        _ => Err(io::Error::other(format!("give one command\n\n{USAGE}"))),
    }
}
