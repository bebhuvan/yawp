//! yawp for Linux: a daemon that keeps a speech model loaded, and the small
//! commands that hotkeys run to control it.

mod bench;
mod capture;
mod control;
mod daemon;
mod paths;
mod typing;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
    time::Instant,
};

use yawp_core::{Engine, PhraseDetector, PhraseRules, for_typing, read_wav};

use crate::control::Command;

const USAGE: &str = "\
yawp: fast local voice typing

  yawp daemon     [--model NAME] [--threads N] [--pause S]  keep the model loaded and wait
  yawp start | stop | toggle | cancel                   control the daemon (bind to keys)
  yawp transcribe [--model NAME] [--threads N] FILE...  print the text of 16 kHz WAV files
  yawp bench      [--model NAME] [--threads N] [--live [--pause S]] DIR
                  accuracy and speed on DIR/*.wav + *.txt; --live decodes phrase by phrase
                  --pause S: silence that ends a phrase (default 0.4 s)

Models live in $XDG_DATA_HOME/yawp/models (default ~/.local/share/yawp/models).
";

const DEFAULT_MODEL: &str = "parakeet-110m";
const DEFAULT_THREADS: u16 = 4;

fn main() -> ExitCode {
    // Arguments that are not valid UTF-8 are refused with a message, not a panic.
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
            eprintln!("yawp: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> io::Result<()> {
    let Some((subcommand, rest)) = args.split_first() else {
        return usage_error("");
    };
    if let Some(command) = Command::parse(subcommand) {
        if !rest.is_empty() {
            return usage_error("control commands take no arguments");
        }
        let reply = control::send(command)?;
        writeln!(io::stdout().lock(), "{reply}")?;
        return Ok(());
    }

    let options = Options::parse(rest)?;
    match subcommand.as_str() {
        "daemon" if options.inputs.is_empty() && !options.live => {
            daemon::run(|| Ok((options.load()?.0, options.load_detector()?)))
        }
        "transcribe" if !options.inputs.is_empty() && !options.live => {
            let (engine, _) = options.load()?;
            let mut out = io::stdout().lock();
            for file in &options.inputs {
                let samples = read_wav(file.as_ref()).map_err(io::Error::other)?;
                let text = engine.transcribe(&samples).map_err(io::Error::other)?;
                writeln!(out, "{}", for_typing(&text).trim_end())?;
            }
            Ok(())
        }
        "bench" if options.inputs.len() == 1 => {
            let (engine, load_time) = options.load()?;
            let detector = if options.live {
                Some(options.load_detector()?)
            } else {
                None
            };
            bench::run(&engine, detector, load_time, options.inputs[0].as_ref())
        }
        "help" | "--help" | "-h" => {
            write!(io::stdout().lock(), "{USAGE}")?;
            Ok(())
        }
        "daemon" | "transcribe" | "bench" => {
            usage_error(&format!("wrong arguments for '{subcommand}'"))
        }
        _ => usage_error(&format!("unknown command '{subcommand}'")),
    }
}

fn usage_error(reason: &str) -> io::Result<()> {
    Err(io::Error::other(format!("{reason}\n\n{USAGE}")))
}

#[derive(Debug)]
struct Options {
    model: String,
    threads: u16,
    live: bool,
    pause: Option<f32>,
    inputs: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> io::Result<Self> {
        let mut options = Self {
            model: DEFAULT_MODEL.into(),
            threads: DEFAULT_THREADS,
            live: false,
            pause: None,
            inputs: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| io::Error::other(format!("{arg} needs a value")))
            };
            match arg.as_str() {
                "--model" => options.model.clone_from(value()?),
                "--live" => options.live = true,
                "--pause" => {
                    options.pause = Some(
                        value()?
                            .parse()
                            .ok()
                            .filter(|&s: &f32| (0.1..=5.0).contains(&s))
                            .ok_or_else(|| io::Error::other("--pause must be 0.1 to 5 seconds"))?,
                    );
                }
                "--threads" => {
                    options.threads =
                        value()?.parse().ok().filter(|&n| n > 0).ok_or_else(|| {
                            io::Error::other("--threads must be a positive number")
                        })?;
                }
                flag if flag.starts_with("--") => {
                    return Err(io::Error::other(format!("unknown option {flag}")));
                }
                input => options.inputs.push(input.to_owned()),
            }
        }
        Ok(options)
    }

    fn load_detector(&self) -> io::Result<PhraseDetector> {
        let mut rules = PhraseRules::default();
        if let Some(pause) = self.pause {
            rules.min_pause_seconds = pause;
        }
        let path = paths::models()?.join("silero-vad/silero_vad.onnx");
        PhraseDetector::load(&path, rules).map_err(io::Error::other)
    }

    fn load(&self) -> io::Result<(Engine, std::time::Duration)> {
        let started = Instant::now();
        let engine = Engine::load(&paths::models()?.join(&self.model), self.threads)
            .map_err(io::Error::other)?;
        Ok((engine, started.elapsed()))
    }
}
