//! The half of yawp that is always running, window open or not. Two threads,
//! each owning its own state:
//!
//! - the control thread serves socket commands one at a time and owns the microphone;
//! - the transcriber thread owns the model and decodes each phrase while the user
//!   is still speaking, so `stop` only waits for the last phrase.
//!
//! The microphone feeds the transcriber directly through a channel; nothing is
//! shared. Everything worth showing is sent to the app's main thread as an
//! [`Event`]. Every failure is also replied to the client and logged, because a
//! hotkey's client has no terminal to show it in.

use std::{
    fs::File,
    io::{self, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use cpal::Stream;
use yawp_core::{Engine, Live, PhraseDetector, PhraseRules, SAMPLE_RATE, for_typing};

use crate::{
    capture,
    control::{self, Command},
    models, paths, typing,
};

/// A recording this long is stopped and typed automatically: the key release
/// that should have ended it was lost, and the microphone must not stay open.
const MAX_RECORDING: Duration = Duration::from_mins(10);

/// How long a client gets to send its command once connected.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

/// What the service tells the app's main thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A model is being loaded.
    Loading(String),
    /// The model is loaded and dictation works.
    Ready(String),
    /// No usable model: not installed, or it failed to load.
    Unavailable(String),
    Recording,
    /// Loudness of the latest audio, 0 to 1.
    Level(f32),
    Transcribing,
    /// A dictation was typed (the text may be empty when nothing was said).
    Typed {
        text: String,
        seconds: f32,
        model: String,
    },
    Cancelled,
    Failed(String),
    /// A client asked to open the window.
    Show,
}

/// Which model to run and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub model: String,
    pub threads: u16,
    pub pause_seconds: f32,
}

enum Job {
    Configure(Config),
    Begin,
    Audio(Vec<f32>),
    /// The microphone failed mid-recording; the dictation cannot be trusted.
    Fault(String),
    /// Finish the dictation and send back its text, length in samples and model.
    End(Sender<Result<(String, usize, String), String>>),
    Abort,
}

/// The running service. Dropping it does not stop the threads; the process
/// ending does.
pub struct Service {
    jobs: Sender<Job>,
    /// Held for the process's lifetime, so only one yawp owns the socket.
    _lock: File,
}

impl Service {
    /// Claims the socket, then starts loading `config` in the background.
    ///
    /// # Errors
    /// When another yawp is running or the socket cannot be created.
    pub fn start(config: Config, events: async_channel::Sender<Event>) -> io::Result<Self> {
        let lock = File::create(paths::lock()?)?;
        lock.try_lock()
            .map_err(|_| io::Error::other("yawp is already running"))?;
        let path = paths::socket()?;
        let listener = bind(&path)?;

        let (jobs, inbox) = mpsc::channel();
        jobs.send(Job::Configure(config))
            .map_err(|_| io::Error::other("transcriber queue closed"))?;
        let transcriber_events = events.clone();
        thread::Builder::new()
            .name("transcriber".into())
            .spawn(move || transcribe(&inbox, &transcriber_events))?;
        let control_jobs = jobs.clone();
        thread::Builder::new()
            .name("control".into())
            .spawn(move || {
                let mut microphone = None;
                for connection in listener.incoming() {
                    match connection {
                        Ok(connection) => {
                            serve(&connection, &mut microphone, &control_jobs, &events);
                        }
                        Err(e) => eprintln!("yawp: control socket: {e}"),
                    }
                }
            })?;
        eprintln!("yawp: listening on {}", path.display());
        Ok(Self { jobs, _lock: lock })
    }

    /// Loads a different model or settings; the current dictation, if any, is dropped.
    pub fn configure(&self, config: Config) {
        if self.jobs.send(Job::Configure(config)).is_err() {
            eprintln!("yawp: {TRANSCRIBER_GONE}");
        }
    }
}

/// Called only while holding the lock, so a socket file found here belongs to
/// a yawp that died and is safe to replace.
fn bind(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    UnixListener::bind(path)
}

/// Sends to the main thread. It lives as long as the process, so a closed
/// channel only happens while exiting, when there is no one left to tell.
fn emit(events: &async_channel::Sender<Event>, event: Event) {
    drop(events.try_send(event));
}

fn serve(
    connection: &UnixStream,
    microphone: &mut Option<Stream>,
    jobs: &Sender<Job>,
    events: &async_channel::Sender<Event>,
) {
    let command = connection
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .and_then(|()| connection.set_write_timeout(Some(CLIENT_TIMEOUT)))
        .and_then(|()| control::read_line(connection))
        .map_err(|e| e.to_string())
        .and_then(|word| Command::parse(&word).ok_or_else(|| format!("unknown command '{word}'")));
    let reply = command
        .clone()
        .and_then(|command| handle(command, microphone, jobs, events));
    let line = match &reply {
        Ok(reply) => format!("{reply}\n"),
        Err(message) => {
            let name = command.map_or("command", Command::name);
            eprintln!("yawp: {name} failed: {message}");
            emit(events, Event::Failed(message.clone()));
            format!("error: {message}\n")
        }
    };
    // The command has already been carried out; a client that left early
    // (a hotkey that does not wait) only misses the reply.
    let mut connection = connection;
    if let Err(e) = connection.write_all(line.as_bytes()) {
        eprintln!("yawp: reply not delivered: {e}");
    }
}

const TRANSCRIBER_GONE: &str = "the transcriber has stopped; restart yawp";

fn handle(
    command: Command,
    microphone: &mut Option<Stream>,
    jobs: &Sender<Job>,
    events: &async_channel::Sender<Event>,
) -> Result<&'static str, String> {
    let send = |job| jobs.send(job).map_err(|_| TRANSCRIBER_GONE.to_owned());
    // Taking the stream out makes every arm decide its fate; dropping it closes the mic.
    match (command, microphone.take()) {
        (Command::Show, stream) => {
            *microphone = stream;
            emit(events, Event::Show);
            Ok("shown")
        }
        (Command::Start | Command::Toggle, None) => {
            send(Job::Begin)?;
            // A failed send means the transcriber is gone; `End` reports that to the user.
            let audio = jobs.clone();
            let faults = jobs.clone();
            let levels = events.clone();
            let stream = capture::start(
                move |piece| {
                    emit(&levels, Event::Level(loudness(piece)));
                    drop(audio.send(Job::Audio(piece.to_vec())));
                },
                move |message| drop(faults.send(Job::Fault(message))),
            );
            match stream {
                Ok(stream) => {
                    *microphone = Some(stream);
                    emit(events, Event::Recording);
                    Ok("recording")
                }
                Err(e) => {
                    send(Job::Abort)?;
                    Err(format!("could not open the microphone ({e})"))
                }
            }
        }
        (Command::Start, Some(stream)) => {
            *microphone = Some(stream);
            Err("already recording".into())
        }
        (Command::Stop | Command::Toggle, Some(stream)) => {
            let stopped = Instant::now();
            // Dropping waits for the audio thread, so no audio can follow `End`.
            drop(stream);
            emit(events, Event::Transcribing);
            let (reply, result) = mpsc::channel();
            send(Job::End(reply))?;
            let (text, samples, model) =
                result.recv().map_err(|_| TRANSCRIBER_GONE.to_owned())??;
            let text = for_typing(&text);
            let decoded = Instant::now();
            typing::type_text(&text).map_err(|e| e.to_string())?;

            #[expect(
                clippy::cast_precision_loss,
                reason = "sample counts are far below 2^52"
            )]
            let seconds = samples as f32 / SAMPLE_RATE as f32;
            // Durations and sizes only: the text itself may be private and is never logged.
            eprintln!(
                "yawp: {seconds:.1} s audio, wait {} ms, type {} ms, {} chars",
                (decoded - stopped).as_millis(),
                decoded.elapsed().as_millis(),
                text.chars().count()
            );
            emit(
                events,
                Event::Typed {
                    text: text.trim_end().to_owned(),
                    seconds,
                    model,
                },
            );
            Ok("typed")
        }
        (Command::Stop, None) => Err("not recording".into()),
        (Command::Cancel, Some(stream)) => {
            drop(stream);
            send(Job::Abort)?;
            emit(events, Event::Cancelled);
            Ok("cancelled")
        }
        (Command::Cancel, None) => Ok("cancelled"),
    }
}

/// Root-mean-square loudness, scaled so ordinary speech fills most of 0 to 1.
fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    #[expect(clippy::cast_precision_loss, reason = "audio pieces are short")]
    let mean = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    (mean.sqrt() * 8.0).min(1.0)
}

struct Loaded {
    config: Config,
    engine: Engine,
    detector: PhraseDetector,
}

fn load(config: &Config) -> Result<Loaded, String> {
    let models_dir = paths::models().map_err(|e| e.to_string())?;
    if !models::installed(&config.model).map_err(|e| e.to_string())? {
        return Err(format!(
            "the model '{}' is not installed; download it in Preferences › Models",
            config.model
        ));
    }
    let engine =
        Engine::load(&models_dir.join(&config.model), config.threads).map_err(|e| e.to_string())?;
    let rules = PhraseRules {
        min_pause_seconds: config.pause_seconds,
        ..PhraseRules::default()
    };
    let detector = PhraseDetector::load(
        &models_dir.join(models::DETECTOR).join("silero_vad.onnx"),
        rules,
    )
    .map_err(|e| format!("voice detector: {e}"))?;
    // The first decode pays one-off setup inside the engine; pay it now, not on
    // the user's first dictation. A model that cannot decode silence is broken.
    engine
        .transcribe(&vec![0.0; SAMPLE_RATE as usize])
        .map_err(|e| format!("warm-up decode failed: {e}"))?;
    Ok(Loaded {
        config: config.clone(),
        engine,
        detector,
    })
}

/// The transcriber thread: loads models and decodes phrases as audio arrives,
/// one dictation at a time.
fn transcribe(inbox: &Receiver<Job>, events: &async_channel::Sender<Event>) {
    let max_samples = SAMPLE_RATE as usize * usize::try_from(MAX_RECORDING.as_secs()).unwrap_or(0);
    let mut loaded: Option<Loaded> = None;
    let mut unavailable = String::from("no model loaded yet");
    let mut live: Option<Live> = None;
    let mut fault = None;
    for job in inbox {
        match job {
            Job::Configure(config) => {
                if loaded.as_ref().is_some_and(|l| l.config == config) {
                    continue;
                }
                live = None;
                // Free the old model before loading the next, so both never sit in memory.
                loaded = None;
                emit(events, Event::Loading(config.model.clone()));
                match load(&config) {
                    Ok(l) => {
                        emit(events, Event::Ready(config.model.clone()));
                        loaded = Some(l);
                    }
                    Err(message) => {
                        eprintln!("yawp: {message}");
                        emit(events, Event::Unavailable(message.clone()));
                        unavailable = message;
                    }
                }
            }
            Job::Begin => {
                live = loaded.as_mut().map(|l| Live::begin(&mut l.detector));
                fault = None;
            }
            Job::Audio(piece) => {
                let (Some(dictation), Some(l)) = (live.as_mut(), loaded.as_mut()) else {
                    continue;
                };
                let before = dictation.samples();
                dictation.feed(&l.engine, &mut l.detector, &piece);
                if before < max_samples && dictation.samples() >= max_samples {
                    eprintln!("yawp: recording reached its time limit; stopping it");
                    // Through the socket like any client, so it is ordered with
                    // the user's own commands; from its own thread, because the
                    // control thread will in turn wait on this one.
                    thread::spawn(|| {
                        if let Err(e) = control::send(Command::Stop) {
                            eprintln!("yawp: automatic stop failed: {e}");
                        }
                    });
                }
            }
            Job::Fault(message) => {
                if live.is_some() {
                    fault.get_or_insert(format!("microphone failed while recording: {message}"));
                }
            }
            Job::End(reply) => {
                let result = match (live.take(), loaded.as_mut(), fault.take()) {
                    (_, _, Some(fault)) => Err(fault),
                    (Some(dictation), Some(l), None) => {
                        let samples = dictation.samples();
                        dictation
                            .finish(&l.engine, &mut l.detector)
                            .map(|text| (text, samples, l.config.model.clone()))
                            .map_err(|e| e.to_string())
                    }
                    (_, None, None) => Err(unavailable.clone()),
                    (None, Some(l), None) => Ok((String::new(), 0, l.config.model.clone())),
                };
                // The control thread waits for this reply; if it is gone, so is the process.
                drop(reply.send(result));
            }
            Job::Abort => live = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::loudness;

    #[test]
    fn loudness_is_zero_for_silence_and_capped_at_one() {
        assert!(loudness(&[]).abs() < f32::EPSILON);
        assert!(loudness(&[0.0; 160]).abs() < f32::EPSILON);
        assert!((loudness(&[1.0; 160]) - 1.0).abs() < f32::EPSILON);
        let speech = loudness(&[0.05; 160]);
        assert!(speech > 0.3 && speech < 0.5);
    }
}
