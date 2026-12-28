//! yawp for Linux: an app that keeps a speech model loaded and types what you
//! say, its window, and the small commands that hotkeys run to control it.

mod app;
mod bench;
mod capture;
mod clean;
mod history;
mod login;
mod models;
mod pages;
mod paths;
mod portal;
mod save;
mod service;
mod settings;
mod sounds;
mod transform;
mod typing;
mod ui;
mod unfinished;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
    sync::atomic::AtomicBool,
    time::Instant,
};

use yawp_core::{Engine, PhraseDetector, PhraseRules, for_typing, read_wav};
use yawp_ctl::Command;

const USAGE: &str = "\
yawp: fast local voice typing

  yawp                                                   open the window (starting yawp if needed)
  yawp daemon                                            run in the background, waiting for hotkeys
  yawp start | stop | toggle | cancel | note            control the running yawp (to bind to a key,
                                                         use yawp-ctl: it starts faster)
  yawp paste-last                                        paste the last dictation again
  yawp fetch [NAME...]                                   list models, or download and verify them
  yawp transcribe [--model NAME] [--threads N] FILE...  print the text of 16 kHz WAV files
  yawp bench      [--model NAME] [--threads N] [--live [--pause S] [--join S]]
                  [--vocabulary FILE] DIR
                  accuracy and speed on DIR/*.wav + *.txt; --live decodes phrase by phrase
                  --pause S: silence that ends a phrase (default 0.8 s)
                  --join S: decode phrases together until they span this long (default 8 s)
                  --vocabulary FILE: names and terms to listen for, one per line

Models live in $XDG_DATA_HOME/yawp/models (default ~/.local/share/yawp/models);
settings in $XDG_CONFIG_HOME/yawp/settings.json; history beside the models.
";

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
        // A running yawp opens its window; otherwise this process becomes yawp.
        return match yawp_ctl::send(Command::Show) {
            Ok(_) => Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                app::run(true)
            }
            Err(e) => Err(e),
        };
    };
    if let Some(command) = Command::parse(subcommand) {
        if !rest.is_empty() {
            return usage_error("control commands take no arguments");
        }
        let reply = yawp_ctl::send(command)?;
        writeln!(io::stdout().lock(), "{reply}")?;
        return Ok(());
    }

    let options = Options::parse(rest)?;
    match subcommand.as_str() {
        "daemon" if rest.is_empty() => app::run(false),
        "fetch" if !options.live => fetch(&options.inputs),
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
        "daemon" | "fetch" | "transcribe" | "bench" => {
            usage_error(&format!("wrong arguments for '{subcommand}'"))
        }
        _ => usage_error(&format!("unknown command '{subcommand}'")),
    }
}

/// Lists the models, or installs the named ones with a progress line.
fn fetch(names: &[String]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    if names.is_empty() {
        for model in models::MODELS {
            let state = if models::installed(model.name)? {
                "installed"
            } else {
                "-"
            };
            writeln!(
                out,
                "{:<16}{:<11}{}  {}",
                model.name, state, model.title, model.summary
            )?;
        }
        for custom in models::custom_models() {
            writeln!(
                out,
                "{:<16}{:<11}{}  Custom ({})",
                custom.name, "installed", custom.name, custom.family
            )?;
        }
        return Ok(());
    }
    for name in names {
        if models::model(name).is_none() && name != models::DETECTOR {
            return Err(io::Error::other(format!(
                "unknown model '{name}' (run yawp fetch)"
            )));
        }
        if models::installed(name)? {
            writeln!(out, "{name}: already installed")?;
            continue;
        }
        let mut shown = 0;
        models::install(
            name,
            &mut |done, total| {
                let percent = done * 100 / total.max(1);
                if percent != shown {
                    shown = percent;
                    eprint!("\r{name}: {percent}%");
                }
            },
            &AtomicBool::new(false),
        )?;
        eprintln!("\r{name}: installed and verified");
    }
    Ok(())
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
    join: Option<f32>,
    vocabulary: Vec<String>,
    inputs: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> io::Result<Self> {
        let defaults = paths::settings()
            .and_then(|path| settings::Settings::load(&path))
            .unwrap_or_default();
        let mut options = Self {
            model: defaults.model,
            threads: defaults.threads,
            live: false,
            pause: None,
            join: None,
            vocabulary: Vec::new(),
            inputs: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| io::Error::other(format!("{arg} needs a value")))
            };
            match arg.as_str() {
                "--model" => {
                    let name = value()?;
                    if !settings::is_valid_model_name(name) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("invalid model name '{name}'"),
                        ));
                    }
                    options.model.clone_from(name);
                }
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
                "--join" => {
                    options.join = Some(
                        value()?
                            .parse()
                            .ok()
                            .filter(|s: &f32| (0.0..=30.0).contains(s))
                            .ok_or_else(|| io::Error::other("--join must be 0 to 30 seconds"))?,
                    );
                }
                "--vocabulary" => {
                    options.vocabulary = std::fs::read_to_string(value()?)?
                        .lines()
                        .map(str::to_owned)
                        .collect();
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
        if let Some(join) = self.join {
            rules.join_seconds = join;
        }
        PhraseDetector::load(&paths::detector()?, rules).map_err(io::Error::other)
    }

    fn load(&self) -> io::Result<(Engine, std::time::Duration)> {
        let started = Instant::now();
        let engine = Engine::load(
            &paths::models()?.join(&self.model),
            self.threads,
            &self.vocabulary,
        )
        .map_err(io::Error::other)?;
        Ok((engine, started.elapsed()))
    }
}
