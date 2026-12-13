//! The long-running process. Two threads, each owning its own state:
//!
//! - the control thread serves socket commands one at a time and owns the microphone;
//! - the transcriber thread owns the model and decodes each phrase while the user
//!   is still speaking, so `stop` only waits for the last phrase.
//!
//! The microphone feeds the transcriber directly through a channel; nothing is shared.
//! Every failure is both replied to the client and logged, because a hotkey's
//! client has no terminal to show it in.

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
use yawp_core::{Engine, Live, PhraseDetector, SAMPLE_RATE, for_typing};

use crate::{
    capture,
    control::{self, Command},
    paths, typing,
};

/// A recording this long is stopped and typed automatically: the key release
/// that should have ended it was lost, and the microphone must not stay open.
const MAX_RECORDING: Duration = Duration::from_mins(10);

/// How long a client gets to send its command once connected.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

enum Job {
    Begin,
    Audio(Vec<f32>),
    /// The microphone failed mid-recording; the dictation cannot be trusted.
    Fault(String),
    /// Finish the dictation and send back its text and length in samples.
    End(Sender<Result<(String, usize), String>>),
    Abort,
}

/// Runs the daemon. The lock and socket are claimed before `load` runs, so a
/// second daemon fails at once instead of loading a model it cannot use.
pub fn run(load: impl FnOnce() -> io::Result<(Engine, PhraseDetector)>) -> io::Result<()> {
    let lock = File::create(paths::lock()?)?;
    lock.try_lock()
        .map_err(|_| io::Error::other("another yawp daemon is already running"))?;
    let path = paths::socket()?;
    let listener = bind(&path)?;

    let (engine, detector) = load()?;
    // The first decode pays one-off setup inside the engine; pay it now, not on
    // the user's first dictation. A model that cannot decode silence is broken.
    engine
        .transcribe(&vec![0.0; SAMPLE_RATE as usize])
        .map_err(|e| io::Error::other(format!("warm-up decode failed: {e}")))?;

    let (jobs, inbox) = mpsc::channel();
    thread::Builder::new()
        .name("transcriber".into())
        .spawn(move || transcribe(&engine, detector, &inbox))?;
    eprintln!("yawp: ready on {}", path.display());

    let mut microphone = None;
    for connection in listener.incoming() {
        match connection {
            Ok(connection) => serve(&connection, &mut microphone, &jobs),
            Err(e) => eprintln!("yawp: control socket: {e}"),
        }
    }
    drop(lock);
    Ok(())
}

/// Called only while holding the lock, so a socket file found here belongs to
/// a daemon that died and is safe to replace.
fn bind(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    UnixListener::bind(path)
}

fn serve(connection: &UnixStream, microphone: &mut Option<Stream>, jobs: &Sender<Job>) {
    let command = connection
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .and_then(|()| connection.set_write_timeout(Some(CLIENT_TIMEOUT)))
        .and_then(|()| control::read_line(connection))
        .map_err(|e| e.to_string())
        .and_then(|word| Command::parse(&word).ok_or_else(|| format!("unknown command '{word}'")));
    let reply = command
        .clone()
        .and_then(|command| handle(command, microphone, jobs));
    let line = match &reply {
        Ok(reply) => format!("{reply}\n"),
        Err(message) => {
            let name = command.map_or("command", Command::name);
            eprintln!("yawp: {name} failed: {message}");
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
) -> Result<&'static str, String> {
    let send = |job| jobs.send(job).map_err(|_| TRANSCRIBER_GONE.to_owned());
    // Taking the stream out makes every arm decide its fate; dropping it closes the mic.
    match (command, microphone.take()) {
        (Command::Start | Command::Toggle, None) => {
            send(Job::Begin)?;
            // A failed send means the transcriber is gone; `End` reports that to the user.
            let audio = jobs.clone();
            let faults = jobs.clone();
            let stream = capture::start(
                move |piece| drop(audio.send(Job::Audio(piece.to_vec()))),
                move |message| drop(faults.send(Job::Fault(message))),
            );
            match stream {
                Ok(stream) => {
                    *microphone = Some(stream);
                    Ok("recording")
                }
                Err(e) => {
                    send(Job::Abort)?;
                    Err(format!("microphone: {e}"))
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
            let (reply, result) = mpsc::channel();
            send(Job::End(reply))?;
            let (text, samples) = result.recv().map_err(|_| TRANSCRIBER_GONE.to_owned())??;
            let text = for_typing(&text);
            let decoded = Instant::now();
            typing::type_text(&text).map_err(|e| e.to_string())?;

            // Durations and sizes only: the text itself may be private and is never logged.
            #[expect(
                clippy::cast_precision_loss,
                reason = "sample counts are far below 2^52"
            )]
            let seconds = samples as f32 / SAMPLE_RATE as f32;
            eprintln!(
                "yawp: {seconds:.1} s audio, wait {} ms, type {} ms, {} chars",
                (decoded - stopped).as_millis(),
                decoded.elapsed().as_millis(),
                text.chars().count()
            );
            Ok("typed")
        }
        (Command::Stop, None) => Err("not recording".into()),
        (Command::Cancel, Some(stream)) => {
            drop(stream);
            send(Job::Abort)?;
            Ok("cancelled")
        }
        (Command::Cancel, None) => Ok("cancelled"),
    }
}

/// The transcriber thread: decodes phrases as audio arrives, one dictation at a time.
fn transcribe(engine: &Engine, mut detector: PhraseDetector, inbox: &Receiver<Job>) {
    let max_samples = SAMPLE_RATE as usize * usize::try_from(MAX_RECORDING.as_secs()).unwrap_or(0);
    let mut live = None;
    let mut samples = 0;
    let mut fault = None;
    for job in inbox {
        match job {
            Job::Begin => {
                live = Some(Live::begin(engine, &mut detector));
                samples = 0;
                fault = None;
            }
            Job::Audio(piece) => {
                let Some(live) = live.as_mut() else { continue };
                live.feed(&piece);
                let before = samples;
                samples += piece.len();
                if before < max_samples && samples >= max_samples {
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
                let result = match (live.take(), fault.take()) {
                    (_, Some(fault)) => Err(fault),
                    (Some(live), None) => live
                        .finish()
                        .map(|text| (text, samples))
                        .map_err(|e| e.to_string()),
                    (None, None) => Ok((String::new(), 0)),
                };
                // The control thread waits for this reply; if it is gone, so is the daemon.
                drop(reply.send(result));
            }
            Job::Abort => live = None,
        }
    }
}
