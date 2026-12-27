//! The half of yawp that is always running, window open or not. Three threads
//! do the work in turn:
//!
//! - the control thread serves commands one at a time and owns the microphone;
//! - the transcriber thread owns the model and decodes each phrase while the user
//!   is still speaking, so `stop` only waits for the last phrase;
//! - the delivery thread waits for each finished text and types it, in order, so
//!   the next dictation can already be recording meanwhile.
//!
//! They pass work on through channels, and the microphone feeds the transcriber
//! the same way. Socket clients are read on threads of their own, so a stalled
//! one never holds up a command. Everything worth showing is sent to the app's main thread as an
//! [`Event`]. Every failure is also replied to the client and logged, because a
//! hotkey's client has no terminal to show it in.

use std::{
    cell::Cell,
    fs::File,
    io::{self, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use yawp_core::{
    Engine, EngineError, FILLERS, Live, PhraseDetector, PhraseRules, Replacements, SAMPLE_RATE,
    SoundAlike, apply_spoken_commands, for_typing, read_wav, replace_words,
};
use yawp_ctl::Command;

use crate::{
    app::now,
    capture::{self, Microphone},
    clean::EarlyClean,
    models, paths,
    transform::{self, TransformBackend},
    typing, unfinished,
};

/// A recording this long is stopped and typed automatically: the key release
/// that should have ended it was lost, and the microphone must not stay open.
const MAX_RECORDING: Duration = Duration::from_mins(10);

/// Speech at least this many seconds long that decodes to nothing counts as failed.
const MIN_UNHEARD: usize = 3;

/// How long a new recording waits to hear that the transcriber took it. Past
/// this it is busy with the last dictation, and the audio queues up behind it.
const BEGIN_WAIT: Duration = Duration::from_millis(100);

/// How long a microphone chosen by name may stay silent before the default one
/// takes over. Earbuds that work give their first sound within two seconds.
const SILENT_MICROPHONE: Duration = Duration::from_secs(5);

/// Unused for this long, the model may have been moved out of memory.
const MAY_BE_SWAPPED: Duration = Duration::from_mins(5);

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
    /// The name of the microphone being recorded from.
    Microphone(String),
    /// Loudness of the latest audio, 0 to 1, or `None` for digital silence: a
    /// live microphone always hears some noise, so nothing at all means it is
    /// muted or, with Bluetooth earbuds, still starting.
    Level(Option<f32>),
    Transcribing,
    /// The oldest dictation being transcribed has its words, or has failed;
    /// `Finished` or `Failed` follows.
    Written,
    /// A dictation finished (the text may be empty when nothing was said).
    /// The text is here whatever became of it, so the app can keep it.
    Finished {
        text: String,
        seconds: f32,
        model: String,
        outcome: Outcome,
    },
    Cancelled,
    /// A failed dictation's audio was kept here; the failure follows.
    Kept(PathBuf),
    Failed(String),
    /// Something to tell the user that did not stop the dictation.
    Notice(String),
    /// A client asked to open the window.
    Show,
}

/// What became of a finished dictation's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Typed,
    /// Typing failed, for this reason.
    NotTyped(String),
    /// A note: kept in history, never typed.
    Note,
    /// A kept recording, decoded again: kept in history, never typed.
    /// Carries the audio path so it is deleted only after history saves it.
    Recovered(PathBuf),
}

/// The open microphone, and whether what it records is a note.
struct OpenMic {
    /// Tells this recording from a later one, for stops that yawp itself asks for.
    number: u64,
    /// Dropping it closes the microphone.
    microphone: Microphone,
    note: bool,
    state: Arc<MicrophoneState>,
    /// When to stop waiting for sound; `None` once that is settled, and for the
    /// default microphone, which has nothing to give way to.
    give_up: Option<Instant>,
}

/// What the thread of an open microphone shares with the others.
#[derive(Debug, Default)]
struct MicrophoneState {
    /// It has given some sound.
    heard: AtomicBool,
    /// Another one took its place, so its faults no longer matter.
    replaced: AtomicBool,
}

impl OpenMic {
    /// How long until its silence is looked into.
    fn patience(&self) -> Option<Duration> {
        self.give_up
            .map(|at| at.saturating_duration_since(Instant::now()))
    }
}

/// Which model to run and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub model: String,
    /// Stream language for language-selectable streaming models; `None` leaves
    /// the model's own default or folder `language` file in place.
    pub language: Option<String>,
    pub threads: u16,
    pub pause_seconds: f32,
    /// Names and terms the speech model should listen for.
    pub vocabulary: Vec<String>,
}

/// What is written instead of what the model heard.
#[derive(Debug, Default)]
pub struct WordRules {
    /// Precompiled exact words or phrases, and what replaces them.
    pub replacements: Replacements,
    /// The vocabulary, by sound.
    pub names: SoundAlike,
}

/// Settings for opt-in AI Auto-clean after local transcription finishes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoCleanOptions {
    pub enabled: bool,
    pub backend: TransformBackend,
    pub vocabulary: Vec<String>,
}

impl AutoCleanOptions {
    /// Whether it is switched on and has somewhere to send text.
    pub fn active(&self) -> bool {
        self.enabled && transform::can_auto_clean(&self.backend)
    }
}

enum Job {
    Configure(Config),
    /// Start the recording with this number.
    Begin(u64, Sender<Result<(), String>>),
    Audio(Vec<f32>),
    /// The microphone failed mid-recording; the dictation cannot be trusted.
    Fault(String, Arc<MicrophoneState>),
    /// Finish the dictation and send back its text, length in samples and model.
    End(Sender<Result<(String, usize, String), String>>),
    Abort,
    /// Words to replace in every finished dictation from now on.
    Words(WordRules),
    /// Deterministic text cleanups applied when a dictation finishes.
    TextOptions {
        spoken_commands: bool,
        drop_fillers: bool,
    },
    /// Opt-in AI Auto-clean applied after local transcription finishes.
    AutoClean(AutoCleanOptions),
    /// Decode a kept recording again.
    Retry(PathBuf),
}

/// What the control thread is told to do, one at a time.
enum Order {
    Client(UnixStream, Command),
    /// yawp stops this recording itself (time limit, failed microphone). By the
    /// time this is read a later recording may be running, which must go on.
    StopRecording(u64),
}

/// Whether dictation can start: `Err` holds why not (no model, or still loading).
/// Written by the transcriber, read by the control thread before opening the mic.
type Availability = Arc<Mutex<Result<(), String>>>;

fn set(availability: &Availability, value: Result<(), String>) {
    *availability.lock().unwrap_or_else(PoisonError::into_inner) = value;
}

/// The running service. Dropping it does not stop the threads; the process
/// ending does.
pub struct Service {
    jobs: Sender<Job>,
    /// The microphone to record from; `None` is the system default.
    microphone: Arc<Mutex<Option<String>>>,
    /// Shared with [`Service::keep_for_page`].
    for_page: Arc<AtomicBool>,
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
        let path = yawp_ctl::socket()?;
        let listener = bind(&path)?;
        if let Ok(dir) = paths::unfinished() {
            match unfinished::recover_spools(&dir) {
                Ok(0) => {}
                Ok(n) => eprintln!("yawp: recovered {n} interrupted recording(s) into unfinished/"),
                Err(e) => eprintln!("yawp: could not scan interrupted recordings: {e}"),
            }
        }

        let (jobs, inbox) = mpsc::channel();
        jobs.send(Job::Configure(config))
            .map_err(|_| io::Error::other("transcriber queue closed"))?;
        let availability: Availability = Arc::new(Mutex::new(Err("the model is loading".into())));
        let (orders, order_inbox) = mpsc::channel();
        let transcriber_orders = orders.clone();
        let transcriber_events = events.clone();
        let transcriber_availability = Arc::clone(&availability);
        thread::Builder::new()
            .name("transcriber".into())
            .spawn(move || {
                let mut transcriber = Transcriber::new(
                    &transcriber_events,
                    &transcriber_availability,
                    transcriber_orders,
                    paths::unfinished(),
                );
                for job in inbox {
                    transcriber.handle(job);
                }
            })?;
        let microphone = Arc::new(Mutex::new(None));
        let (deliveries, delivery_inbox) = mpsc::channel();
        let delivery_events = events.clone();
        thread::Builder::new()
            .name("delivery".into())
            .spawn(move || deliver_in_order(&delivery_inbox, &delivery_events))?;
        let for_page = Arc::<AtomicBool>::default();
        let control = Control {
            jobs: jobs.clone(),
            deliveries,
            events,
            availability,
            microphone: Arc::clone(&microphone),
            for_page: Arc::clone(&for_page),
            recordings: Cell::new(0),
        };
        thread::Builder::new()
            .name("control".into())
            .spawn(move || {
                let mut open: Option<OpenMic> = None;
                loop {
                    let order = match open.as_ref().and_then(OpenMic::patience) {
                        Some(patience) => order_inbox.recv_timeout(patience),
                        None => order_inbox.recv().map_err(RecvTimeoutError::from),
                    };
                    match order {
                        Ok(order) => serve(order, &mut open, &control),
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(open) = &mut open {
                                leave_if_silent(open, &control, capture::default_name, |chosen| {
                                    listen(chosen, &control)
                                });
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })?;
        thread::Builder::new()
            .name("control-accept".into())
            .spawn(move || run_socket_server(&listener, &orders, CLIENT_TIMEOUT))?;
        eprintln!("yawp: listening on {}", path.display());
        Ok(Self {
            jobs,
            microphone,
            for_page,
            _lock: lock,
        })
    }

    /// Records from the microphone with this name from the next dictation on;
    /// `None` follows the system default.
    pub fn set_microphone(&self, name: Option<String>) {
        *self
            .microphone
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = name;
    }

    /// The dictation being recorded goes into a page of yawp's own, which places
    /// the words itself: it is not typed, however it was started.
    pub fn keep_for_page(&self) {
        self.for_page.store(true, Ordering::Release);
    }

    /// Applies these rules to every dictation that finishes from now on.
    pub fn set_words(&self, words: WordRules) {
        if self.jobs.send(Job::Words(words)).is_err() {
            eprintln!("yawp: {TRANSCRIBER_GONE}");
        }
    }

    /// Updates spoken command and filler-word options for subsequent dictations.
    pub fn set_text_options(&self, spoken_commands: bool, drop_fillers: bool) {
        if self
            .jobs
            .send(Job::TextOptions {
                spoken_commands,
                drop_fillers,
            })
            .is_err()
        {
            eprintln!("yawp: {TRANSCRIBER_GONE}");
        }
    }

    /// Updates opt-in AI Auto-clean and personal vocabulary for subsequent dictations.
    pub fn set_auto_clean(&self, options: AutoCleanOptions) {
        if self.jobs.send(Job::AutoClean(options)).is_err() {
            eprintln!("yawp: {TRANSCRIBER_GONE}");
        }
    }

    /// Decodes a kept recording again with the model loaded now.
    pub fn retry(&self, path: PathBuf) {
        if self.jobs.send(Job::Retry(path)).is_err() {
            eprintln!("yawp: {TRANSCRIBER_GONE}");
        }
    }

    /// Loads a different model or settings once the current dictation, if any, ends.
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

/// Why a command did not do what it asked.
#[derive(Debug, PartialEq)]
enum Failure {
    /// Nothing the user needs to see: a repeated key press, a stray client, or a
    /// problem already shown another way. Only the client is told.
    Quiet(String),
    /// The user pressed the shortcut and nothing will be typed: show why.
    Shown(String),
}

impl Failure {
    fn message(&self) -> &str {
        match self {
            Self::Quiet(message) | Self::Shown(message) => message,
        }
    }
}

/// What the control thread works with, besides the open microphone.
struct Control {
    jobs: Sender<Job>,
    /// With the client to answer, if one asked.
    deliveries: Sender<(Option<UnixStream>, Delivery)>,
    events: async_channel::Sender<Event>,
    availability: Availability,
    /// Shared with [`Service::set_microphone`].
    microphone: Arc<Mutex<Option<String>>>,
    /// Shared with [`Service::keep_for_page`].
    for_page: Arc<AtomicBool>,
    /// How many recordings have begun: the number of the latest.
    recordings: Cell<u64>,
}

/// Text to put into the focused window, in the order it was asked for.
enum Delivery {
    /// A dictation that has just stopped, its text still on the way.
    Dictation {
        text: Receiver<Result<(String, usize, String), String>>,
        stopped: Instant,
        note: bool,
    },
    PasteLast,
}

const MAX_PENDING_READERS: usize = 64;

struct ReaderGuard(Arc<AtomicUsize>);

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Accepts incoming socket connections and reads their command lines concurrently
/// (up to [`MAX_PENDING_READERS`]) before queuing valid commands onto the single
/// serialized control loop, so idle or slowloris peers cannot stall hotkeys.
fn run_socket_server(listener: &UnixListener, orders: &Sender<Order>, read_timeout: Duration) {
    let in_flight = Arc::new(AtomicUsize::new(0));
    for connection in listener.incoming() {
        let connection = match connection {
            Ok(connection) => connection,
            Err(e) => {
                eprintln!("yawp: control socket: {e}");
                continue;
            }
        };
        if in_flight
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < MAX_PENDING_READERS).then_some(n + 1)
            })
            .is_err()
        {
            let mut conn = connection;
            let _ = conn.set_write_timeout(Some(read_timeout));
            let _ = conn.write_all(b"error: too many pending connections\n");
            continue;
        }
        let guard = ReaderGuard(Arc::clone(&in_flight));
        let orders = orders.clone();
        if let Err(e) = thread::Builder::new()
            .name("control-read".into())
            .spawn(move || {
                let _guard = guard;
                let _ = connection.set_write_timeout(Some(read_timeout));
                match yawp_ctl::read_line_with_timeout(&connection, read_timeout) {
                    Ok(word) => {
                        if let Some(command) = Command::parse(&word) {
                            let _ = orders.send(Order::Client(connection, command));
                        } else {
                            let message = format!("unknown command '{word}'");
                            eprintln!("yawp: command failed: {message}");
                            let mut conn = connection;
                            if let Err(e) = conn.write_all(format!("error: {message}\n").as_bytes())
                            {
                                eprintln!("yawp: reply not delivered: {e}");
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("yawp: command failed: {e}");
                        let mut conn = connection;
                        if let Err(write_err) = conn.write_all(format!("error: {e}\n").as_bytes()) {
                            eprintln!("yawp: reply not delivered: {write_err}");
                        }
                    }
                }
            })
        {
            eprintln!("yawp: could not spawn socket reader: {e}");
        }
    }
}

fn serve(order: Order, microphone: &mut Option<OpenMic>, control: &Control) {
    let (connection, command) = match order {
        Order::Client(connection, command) => (Some(connection), command),
        Order::StopRecording(number) => {
            if microphone.as_ref().is_none_or(|open| open.number != number) {
                return;
            }
            (None, Command::Stop)
        }
    };
    let ready = control
        .availability
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let outcome = decide(command, microphone.is_some(), ready)
        .and_then(|step| carry_out(step, microphone, control));
    match outcome {
        Ok(Done::Now(reply)) => answer(connection, command.name(), Ok(reply), &control.events),
        // Answered once the text has arrived.
        Ok(Done::Later(delivery)) => {
            if control.deliveries.send((connection, delivery)).is_err() {
                eprintln!("yawp: the delivery thread has stopped; restart yawp");
            }
        }
        Err(failure) => answer(connection, command.name(), Err(failure), &control.events),
    }
}

/// Types each text in turn and answers its client.
fn deliver_in_order(
    inbox: &Receiver<(Option<UnixStream>, Delivery)>,
    events: &async_channel::Sender<Event>,
) {
    let mut last_text = None;
    for (connection, delivery) in inbox {
        let (name, outcome) = match delivery {
            Delivery::Dictation {
                text,
                stopped,
                note,
            } => ("stop", finish(&text, stopped, note, &mut last_text, events)),
            Delivery::PasteLast => ("paste-last", paste_last(last_text.as_deref())),
        };
        answer(connection, name, outcome, events);
    }
}

/// Tells the client how its command went, and the user too when it matters.
fn answer(
    connection: Option<UnixStream>,
    name: &str,
    outcome: Result<&'static str, Failure>,
    events: &async_channel::Sender<Event>,
) {
    let line = match outcome {
        Ok(reply) => format!("{reply}\n"),
        Err(failure) => {
            eprintln!("yawp: {name} failed: {}", failure.message());
            if let Failure::Shown(message) = &failure {
                emit(events, Event::Failed(message.clone()));
            }
            format!("error: {}\n", failure.message())
        }
    };
    // The command has already been carried out; a client that left early
    // (a hotkey that does not wait) only misses the reply.
    if let Some(mut connection) = connection
        && let Err(e) = connection.write_all(line.as_bytes())
    {
        eprintln!("yawp: reply not delivered: {e}");
    }
}

const TRANSCRIBER_GONE: &str = "the transcriber has stopped; restart yawp";

/// What a command does, given whether the microphone is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Show,
    PasteLast,
    Record {
        note: bool,
    },
    /// `note` makes the recording a note even if it began as a dictation: the
    /// record button is in yawp's own window, where typing would land.
    Finish {
        note: bool,
    },
    Cancel,
    Nothing,
}

/// What carrying out a command led to.
enum Done {
    Now(&'static str),
    Later(Delivery),
}

/// Decides what a command does. Kept apart from doing it, so every
/// combination of command and state is tested.
fn decide(command: Command, recording: bool, ready: Result<(), String>) -> Result<Step, Failure> {
    match (command, recording) {
        (Command::Show, _) => Ok(Step::Show),
        (Command::PasteLast, false) => Ok(Step::PasteLast),
        (Command::Start | Command::Toggle | Command::Note, false) => match ready {
            Ok(()) => Ok(Step::Record {
                note: command == Command::Note,
            }),
            // Opening the mic now would record audio no model can turn into text.
            Err(why) => Err(Failure::Shown(why)),
        },
        // A key held down repeats; the recording already running is the right one.
        (Command::Start | Command::PasteLast, true) => {
            Err(Failure::Quiet("already recording".into()))
        }
        (Command::Stop | Command::Toggle, true) => Ok(Step::Finish { note: false }),
        (Command::Note, true) => Ok(Step::Finish { note: true }),
        (Command::Stop, false) => Err(Failure::Quiet("not recording".into())),
        (Command::Cancel, true) => Ok(Step::Cancel),
        (Command::Cancel, false) => Ok(Step::Nothing),
    }
}

fn carry_out(
    step: Step,
    microphone: &mut Option<OpenMic>,
    control: &Control,
) -> Result<Done, Failure> {
    let Control { jobs, events, .. } = control;
    let send = |job| {
        jobs.send(job)
            .map_err(|_| Failure::Shown(TRANSCRIBER_GONE.to_owned()))
    };
    match step {
        Step::Show => {
            emit(events, Event::Show);
            Ok(Done::Now("shown"))
        }
        Step::PasteLast => Ok(Done::Later(Delivery::PasteLast)),
        Step::Record { note } => {
            let number = control.recordings.get() + 1;
            control.recordings.set(number);
            let (reply, started) = mpsc::channel();
            send(Job::Begin(number, reply))?;
            match started.recv_timeout(BEGIN_WAIT) {
                Ok(started) => started.map_err(Failure::Shown)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Shown(TRANSCRIBER_GONE.to_owned()));
                }
            }
            let chosen = control
                .microphone
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            match listen(chosen.as_deref(), control) {
                Ok((stream, state)) => {
                    control.for_page.store(false, Ordering::Release);
                    let name = stream.name.clone();
                    *microphone = Some(OpenMic {
                        number,
                        microphone: stream,
                        note,
                        state,
                        give_up: name.is_some().then(|| Instant::now() + SILENT_MICROPHONE),
                    });
                    // First, as the app forgets the last microphone's name when it hears this.
                    emit(events, Event::Recording);
                    name_microphone(name, events);
                    Ok(Done::Now("recording"))
                }
                Err(e) => {
                    send(Job::Abort)?;
                    Err(Failure::Shown(format!(
                        "could not open the microphone ({e})"
                    )))
                }
            }
        }
        Step::Finish { note } => {
            let stopped = Instant::now();
            // Dropping waits for the audio thread, so no audio can follow `End`.
            let live = microphone.take();
            let note = note
                || live.is_some_and(|live| live.note)
                || control.for_page.load(Ordering::Acquire);
            emit(events, Event::Transcribing);
            let (reply, text) = mpsc::channel();
            send(Job::End(reply))?;
            Ok(Done::Later(Delivery::Dictation {
                text,
                stopped,
                note,
            }))
        }
        Step::Cancel => {
            drop(microphone.take());
            send(Job::Abort)?;
            emit(events, Event::Cancelled);
            Ok(Done::Now("cancelled"))
        }
        Step::Nothing => Ok(Done::Now("cancelled")),
    }
}

/// Opens a microphone and feeds the transcriber from it.
fn listen(
    chosen: Option<&str>,
    control: &Control,
) -> Result<(Microphone, Arc<MicrophoneState>), cpal::Error> {
    let audio = control.jobs.clone();
    let faults = control.jobs.clone();
    let levels = control.events.clone();
    let state = Arc::<MicrophoneState>::default();
    let (hearing, failing) = (Arc::clone(&state), Arc::clone(&state));
    let microphone = capture::start(
        chosen,
        move |piece| {
            let level = loudness(piece);
            if level.is_some() {
                hearing.heard.store(true, Ordering::Release);
            }
            emit(&levels, Event::Level(level));
            drop(audio.send(Job::Audio(piece.to_vec())));
        },
        move |message| drop(faults.send(Job::Fault(message, Arc::clone(&failing)))),
    )?;
    Ok((microphone, state))
}

/// Goes on with the default microphone when the chosen one has given no sound at
/// all, as earbuds do when their Bluetooth link breaks. The recording goes on.
/// Either way the user is told: nobody should talk to a microphone that is deaf.
fn leave_if_silent(
    open: &mut OpenMic,
    control: &Control,
    default_name: impl FnOnce() -> Option<String>,
    listen: impl FnOnce(Option<&str>) -> Result<(Microphone, Arc<MicrophoneState>), cpal::Error>,
) {
    open.give_up = None;
    if open.state.heard.load(Ordering::Acquire) {
        return;
    }
    let tell = |message| emit(&control.events, Event::Notice(message));
    let silent = open.microphone.name.clone();
    let instead = default_name();
    let same = instead == silent;
    let silent = silent.unwrap_or_else(|| "The microphone".into());
    if same {
        tell(format!(
            "{silent} gives no sound, and it is also the system's default. Choose another microphone in Preferences."
        ));
        return;
    }
    // Before the other is opened, as this one may fail in the meantime.
    open.state.replaced.store(true, Ordering::Release);
    match listen(None) {
        Ok((microphone, state)) => {
            open.microphone = microphone;
            open.state = state;
            eprintln!("yawp: microphone '{silent}' gives no sound; using the default");
            let through = instead.as_deref().unwrap_or("the default microphone");
            tell(format!(
                "{silent} gives no sound, so yawp now listens through {through}. Please say it again."
            ));
            name_microphone(instead, &control.events);
        }
        Err(e) => {
            open.state.replaced.store(false, Ordering::Release);
            eprintln!("yawp: microphone '{silent}' gives no sound; the default failed: {e}");
            tell(format!(
                "{silent} gives no sound, and the default microphone could not be opened ({e})"
            ));
        }
    }
}

/// Tells the app which microphone is open. Asking for the default one's name
/// runs a program, so it is done aside: nobody waits for it to record or stop.
fn name_microphone(name: Option<String>, events: &async_channel::Sender<Event>) {
    let events = events.clone();
    let asked = thread::Builder::new()
        .name("microphone name".into())
        .spawn(move || {
            if let Some(name) = name.or_else(capture::default_name) {
                emit(&events, Event::Microphone(name));
            }
        });
    if let Err(e) = asked {
        eprintln!("yawp: the microphone's name: {e}");
    }
}

fn paste_last(text: Option<&str>) -> Result<&'static str, Failure> {
    let text = text.ok_or_else(|| Failure::Shown("no dictation to paste yet".into()))?;
    typing::type_text(text)
        .map(|()| "pasted")
        .map_err(|e| Failure::Shown(format!("could not paste: {e}")))
}

/// Waits for a dictation's text and hands it on: typed, or kept as a note.
fn finish(
    result: &Receiver<Result<(String, usize, String), String>>,
    stopped: Instant,
    note: bool,
    last_text: &mut Option<String>,
    events: &async_channel::Sender<Event>,
) -> Result<&'static str, Failure> {
    let result = result
        .recv()
        .map_err(|_| TRANSCRIBER_GONE.to_owned())
        .and_then(|result| result);
    emit(events, Event::Written);
    let (text, samples, model) = result.map_err(Failure::Shown)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "sample counts are far below 2^52"
    )]
    let seconds = samples as f32 / SAMPLE_RATE as f32;
    let waited = stopped.elapsed();
    let formatted = for_typing(&text);
    if !formatted.is_empty() {
        *last_text = Some(formatted.clone());
    }
    if note {
        emit(
            events,
            Event::Finished {
                text: text.trim().to_owned(),
                seconds,
                model,
                outcome: Outcome::Note,
            },
        );
        return Ok("saved");
    }
    deliver(&formatted, seconds, model, events, |text| {
        let typing = Instant::now();
        let typed = typing::type_text(text);
        // Durations and sizes only: the text itself may be private and is never logged.
        eprintln!(
            "yawp: {seconds:.1} s audio, wait {} ms, type {} ms, {} chars",
            waited.as_millis(),
            typing.elapsed().as_millis(),
            text.chars().count()
        );
        typed
    })
}

/// Types a finished dictation and hands it to the app either way: text that
/// could not be typed must still reach history, not vanish.
fn deliver(
    text: &str,
    seconds: f32,
    model: String,
    events: &async_channel::Sender<Event>,
    type_text: impl FnOnce(&str) -> io::Result<()>,
) -> Result<&'static str, Failure> {
    let typed = type_text(text).map_err(|e| e.to_string());
    emit(
        events,
        Event::Finished {
            text: text.trim_end().to_owned(),
            seconds,
            model,
            outcome: typed
                .clone()
                .map_or_else(Outcome::NotTyped, |()| Outcome::Typed),
        },
    );
    // The app shows the typing failure itself, with what became of the text.
    typed.map(|()| "typed").map_err(Failure::Quiet)
}

/// Loudness for the voice line on a decibel scale, as on the phone
/// (`loudnessFromRms`; DECISIONS.md D41, D61): -55 dBFS, a quiet room, is 0 and
/// -15 dBFS is 1. `None` is digital silence.
fn loudness(samples: &[f32]) -> Option<f32> {
    if samples.iter().all(|s| *s == 0.0) {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "audio pieces are short")]
    let mean = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    Some(((20.0 * mean.sqrt().log10() + 55.0) / 40.0).clamp(0.0, 1.0))
}

struct Loaded {
    config: Config,
    engine: Engine,
    detector: PhraseDetector,
}

fn load(config: &Config, events: &async_channel::Sender<Event>) -> Result<Loaded, String> {
    let models_dir = paths::models().map_err(|e| e.to_string())?;
    if !models::installed(&config.model).map_err(|e| e.to_string())? {
        return Err(format!(
            "the model '{}' is not installed; download it in Preferences › Models",
            config.model
        ));
    }
    let dir = models_dir.join(&config.model);
    let mut engine = match Engine::load(&dir, config.threads, &config.vocabulary) {
        // Dictation without the vocabulary beats no dictation.
        Err(why @ EngineError::Vocabulary { .. }) => {
            emit(
                events,
                Event::Notice(format!("{why}; dictating without it")),
            );
            Engine::load(&dir, config.threads, &[])
        }
        loaded => loaded,
    }
    .map_err(|e| e.to_string())?;
    if let Some(lang) = &config.language {
        engine.set_language(Some(lang.clone()));
    }
    let detector = detector(config)?;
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

/// The voice detector is small and loads in milliseconds, so a changed pause
/// replaces only it, never the speech model.
fn detector(config: &Config) -> Result<PhraseDetector, String> {
    let rules = PhraseRules {
        min_pause_seconds: config.pause_seconds,
        ..PhraseRules::default()
    };
    PhraseDetector::load(&paths::detector().map_err(|e| e.to_string())?, rules)
        .map_err(|e| format!("voice detector: {e}"))
}

/// Brings the loaded model in line with `config`, reloading only what changed.
fn configure(
    loaded: &mut Option<Loaded>,
    config: Config,
    events: &async_channel::Sender<Event>,
    availability: &Availability,
) {
    if let Some(l) = loaded.as_mut()
        && l.config.model == config.model
        && l.config.threads == config.threads
        && l.engine.update_vocabulary(&config.vocabulary)
    {
        if l.config.language != config.language
            && let Some(lang) = &config.language
        {
            l.engine.set_language(Some(lang.clone()));
        }
        if (l.config.pause_seconds - config.pause_seconds).abs() > f32::EPSILON {
            match detector(&config) {
                Ok(detector) => {
                    l.detector = detector;
                    l.config = config;
                }
                Err(message) => {
                    eprintln!("yawp: {message}; keeping the previous pause");
                    l.config.vocabulary = config.vocabulary;
                    l.config.language = config.language;
                }
            }
        } else {
            l.config = config;
        }
        return;
    }
    set(availability, Err(format!("{} is loading", config.model)));
    // Free the old model before loading the next, so both never sit in memory.
    *loaded = None;
    emit(events, Event::Loading(config.model.clone()));
    match load(&config, events) {
        Ok(l) => {
            emit(events, Event::Ready(config.model.clone()));
            *loaded = Some(l);
            set(availability, Ok(()));
        }
        Err(message) => {
            eprintln!("yawp: {message}");
            emit(events, Event::Unavailable(message.clone()));
            set(availability, Err(message));
        }
    }
}

/// The transcriber thread: loads models and decodes phrases as audio arrives,
/// one dictation at a time. This is what it holds between jobs.
struct Transcriber<'a> {
    events: &'a async_channel::Sender<Event>,
    availability: &'a Availability,
    orders: Sender<Order>,
    /// Where recordings that failed are kept.
    unfinished: io::Result<PathBuf>,
    loaded: Option<Loaded>,
    /// When the model was last loaded or used.
    used: Instant,
    /// The number of the current recording.
    recording: u64,
    /// Why the current recording could not begin. The control thread waits only a
    /// moment for the answer, so the microphone may already be open and heard.
    refused: Option<String>,
    live: Option<Live>,
    /// Crash-safe streaming audio spool for the recording in progress.
    spool: Option<unfinished::Spool>,
    /// Closed spool left after a write failure, discarded once the dictation ends cleanly.
    failed_spool: Option<PathBuf>,
    /// Why the current dictation cannot be trusted, if the microphone failed.
    fault: Option<String>,
    /// A change that arrives mid-dictation waits for it to end, so it is not lost.
    pending: Option<Config>,
    /// Whether the active recording's model and language write English only (D86).
    session_english: Option<bool>,
    words: WordRules,
    spoken_commands: bool,
    drop_fillers: bool,
    auto_clean: AutoCleanOptions,
    /// Sentences of the recording in progress already being cleaned.
    early: EarlyClean,
    /// Why Auto-clean last failed, so the same reason is not shown every time.
    clean_problem: Option<String>,
}

impl<'a> Transcriber<'a> {
    fn new(
        events: &'a async_channel::Sender<Event>,
        availability: &'a Availability,
        orders: Sender<Order>,
        unfinished: io::Result<PathBuf>,
    ) -> Self {
        Self {
            events,
            availability,
            orders,
            unfinished,
            loaded: None,
            used: Instant::now(),
            recording: 0,
            refused: None,
            live: None,
            spool: None,
            failed_spool: None,
            fault: None,
            pending: None,
            session_english: None,
            words: WordRules::default(),
            spoken_commands: true,
            drop_fillers: false,
            auto_clean: AutoCleanOptions::default(),
            early: EarlyClean::default(),
            clean_problem: None,
        }
    }

    fn unfinished(&self) -> io::Result<&Path> {
        self.unfinished
            .as_deref()
            .map_err(|e| io::Error::new(e.kind(), e.to_string()))
    }

    fn discard_failed_spool(&mut self) {
        if let Some(path) = self.failed_spool.take()
            && let Err(e) = unfinished::remove(&path)
        {
            eprintln!("yawp: could not remove failed recording spool: {e}");
        }
    }

    fn start_spool(&mut self) {
        self.spool = self
            .unfinished()
            .and_then(|dir| unfinished::Spool::start(dir, now()))
            .map_err(|e| eprintln!("yawp: could not start recording spool: {e}"))
            .ok();
    }

    /// Reads a long unused model back into memory while the user starts to speak,
    /// instead of after they stop. The login service never swaps (DECISIONS.md D67);
    /// a yawp started by hand can. Skipped for streaming models, whose first live
    /// audio chunk pages weights in directly without a throwaway silence stream.
    fn wake(&mut self) {
        if self.used.elapsed() >= MAY_BE_SWAPPED
            && let Some(l) = &self.loaded
            && !l.engine.is_streaming()
            && let Err(e) = l.engine.transcribe(&vec![0.0; SAMPLE_RATE as usize])
        {
            eprintln!("yawp: waking the model: {e}");
        }
        self.used = Instant::now();
    }

    fn stop_recording(&self) {
        // The control thread lives as long as the process.
        drop(self.orders.send(Order::StopRecording(self.recording)));
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Configure(config) => {
                if self.live.is_some() {
                    self.pending = Some(config);
                } else {
                    configure(&mut self.loaded, config, self.events, self.availability);
                }
            }
            Job::Begin(number, reply) => {
                if let Some(spool) = self.spool.take() {
                    spool.discard();
                }
                self.discard_failed_spool();
                self.recording = number;
                self.fault = None;
                self.early = EarlyClean::default();
                self.session_english = self
                    .loaded
                    .as_ref()
                    .map(|l| models::writes_english(&l.config.model, l.config.language.as_deref()));
                self.live = self.loaded.as_mut().map(|l| Live::begin(&mut l.detector));
                self.refused = None;
                let started = if self.live.is_some() {
                    self.start_spool();
                    Ok(())
                } else {
                    let why = self
                        .availability
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone()
                        .err()
                        .unwrap_or_else(|| "no model is loaded".into());
                    self.refused = Some(why.clone());
                    Err(why)
                };
                drop(reply.send(started));
                self.wake();
            }
            Job::Audio(piece) => self.hear(&piece),
            Job::Fault(message, microphone) => {
                if microphone.replaced.load(Ordering::Acquire) {
                    eprintln!("yawp: the microphone that was left failed: {message}");
                } else if self.live.is_some() && self.fault.is_none() {
                    self.fault = Some(format!("microphone failed while recording: {message}"));
                    self.stop_recording();
                }
            }
            Job::End(reply) => {
                let result = self.end();
                // The control thread waits for this reply; if it is gone, so is the process.
                drop(reply.send(result));
            }
            Job::Abort => {
                self.live = None;
                self.refused = None;
                self.early = EarlyClean::default();
                self.session_english = None;
                self.fault = None;
                if let Some(spool) = self.spool.take() {
                    spool.discard();
                }
                self.discard_failed_spool();
            }
            Job::Words(words) => self.words = words,
            Job::TextOptions {
                spoken_commands,
                drop_fillers,
            } => {
                self.spoken_commands = spoken_commands;
                self.drop_fillers = drop_fillers;
            }
            Job::AutoClean(options) => self.auto_clean = options,
            Job::Retry(path) => self.retry(&path),
        }
        if self.live.is_none()
            && let Some(config) = self.pending.take()
        {
            configure(&mut self.loaded, config, self.events, self.availability);
        }
    }

    fn hear(&mut self, piece: &[f32]) {
        let max_samples =
            SAMPLE_RATE as usize * usize::try_from(MAX_RECORDING.as_secs()).unwrap_or(0);
        if self.refused.is_some() && self.spool.is_none() {
            self.start_spool();
            self.stop_recording();
        }
        if let Some(spool) = self.spool.as_mut()
            && let Err(e) = spool.append(piece)
        {
            eprintln!("yawp: recording spool write failed: {e}");
            if let Some(spool) = self.spool.take() {
                self.failed_spool = Some(spool.close_without_deleting());
            }
        }
        let (Some(dictation), Some(l)) = (self.live.as_mut(), self.loaded.as_mut()) else {
            return;
        };
        let before = dictation.samples();
        let prev_settled_len = dictation.settled().len();
        dictation.feed(&l.engine, &mut l.detector, piece);
        if self.auto_clean.active() && dictation.settled().len() != prev_settled_len {
            let english = self.session_english.unwrap_or(false);
            self.early
                .hear(dictation.settled(), &self.auto_clean, |text| {
                    tidy_text(
                        text,
                        &self.words,
                        english,
                        self.spoken_commands,
                        self.drop_fillers,
                    )
                });
        }
        if before < max_samples && dictation.samples() >= max_samples {
            eprintln!("yawp: recording reached its time limit; stopping it");
            self.stop_recording();
        }
    }

    /// Finishes the dictation: its text, length in samples and model. One that
    /// fails keeps its audio, so it can be tried again rather than lost.
    fn end(&mut self) -> Result<(String, usize, String), String> {
        let spool = self.spool.take();
        let failed_spool = self.failed_spool.take();
        let session_english = self.session_english.take();
        let Some(mut dictation) = self.live.take() else {
            let why = self
                .refused
                .take()
                .unwrap_or_else(|| "no dictation was in progress".into());
            return Err(match spool.map(unfinished::Spool::into_wav) {
                Some(Ok(Some(path))) => {
                    if failed_spool
                        .as_deref()
                        .is_some_and(unfinished::is_recoverable)
                    {
                        emit(self.events, Event::Kept(path));
                        format!(
                            "{why}. Part of the recording is kept, and an earlier part comes back when yawp next starts"
                        )
                    } else {
                        if let Some(path) = failed_spool {
                            let _ = unfinished::remove(&path);
                        }
                        self.kept(&why, path)
                    }
                }
                Some(Err(e)) => left_behind(&why, &e),
                Some(Ok(None)) | None => {
                    if let Some(path) = failed_spool {
                        if unfinished::is_recoverable(&path) {
                            left_behind_partial(
                                &why,
                                &io::Error::other("recording spool stopped accepting writes"),
                            )
                        } else {
                            let _ = unfinished::remove(&path);
                            why
                        }
                    } else {
                        why
                    }
                }
            });
        };
        self.used = Instant::now();
        let samples = dictation.samples();
        // Connecting overlaps with the last of the decoding.
        let connection = if self.auto_clean.active() && self.fault.is_none() {
            transform::Connection::open(&self.auto_clean.backend)
                .map_err(|e| eprintln!("yawp: could not connect for auto-clean early: {e}"))
                .ok()
                .flatten()
        } else {
            None
        };
        let started = Instant::now();
        let result = match (self.fault.take(), self.loaded.as_mut()) {
            (Some(fault), _) => Err(fault),
            (None, Some(l)) => dictation
                .finish(&l.engine, &mut l.detector)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    // Seconds of speech that became no words at all are worth keeping.
                    if text.trim().is_empty()
                        && dictation.found_speech()
                        && samples >= MIN_UNHEARD * SAMPLE_RATE as usize
                    {
                        Err("No words were recognised".into())
                    } else {
                        let english = session_english.unwrap_or_else(|| {
                            models::writes_english(&l.config.model, l.config.language.as_deref())
                        });
                        Ok((text, l.config.model.clone(), english))
                    }
                }),
            (None, None) => Err("no model is loaded".into()),
        };
        let decoded = started.elapsed();
        let tidying = Instant::now();
        let result = result.map(|(text, model, english)| {
            let text = self.polish(&text, english, connection);
            eprintln!(
                "yawp: decoded in {} ms, tidied in {} ms",
                decoded.as_millis(),
                tidying.elapsed().as_millis()
            );
            (text, samples, model)
        });
        match result {
            Ok(finished) => {
                if let Some(spool) = spool {
                    spool.discard();
                }
                if let Some(path) = failed_spool
                    && let Err(e) = unfinished::remove(&path)
                {
                    eprintln!("yawp: could not remove failed recording spool: {e}");
                }
                Ok(finished)
            }
            Err(why) => Err(self.keep(&why, &dictation.into_audio(), spool, failed_spool)),
        }
    }

    /// Tidies a finished dictation and, when switched on, auto-cleans it. If that
    /// fails the words stay as heard, and the user is told why once.
    fn polish(
        &mut self,
        text: &str,
        english: bool,
        connection: Option<transform::Connection>,
    ) -> String {
        let text = tidy_text(
            text,
            &self.words,
            english,
            self.spoken_commands,
            self.drop_fillers,
        );
        let cleaned = std::mem::take(&mut self.early).finish(&text, &self.auto_clean, connection);
        if let Some(why) = &cleaned.problem
            && cleaned.problem != self.clean_problem
        {
            emit(
                self.events,
                Event::Notice(format!(
                    "Auto-clean didn't work, so your words are as heard ({why})"
                )),
            );
        }
        self.clean_problem = cleaned.problem;
        cleaned.text
    }

    /// Keeps a failed dictation's audio and says so in the message. Under half
    /// a second holds nothing worth trying again.
    fn keep(
        &self,
        why: &str,
        audio: &[f32],
        spool: Option<unfinished::Spool>,
        failed_spool: Option<PathBuf>,
    ) -> String {
        let saved = if audio.len() < SAMPLE_RATE as usize / 2 {
            Ok(None)
        } else {
            self.unfinished()
                .and_then(|dir| unfinished::keep(dir, audio, now()))
                .map(Some)
        };
        match (saved, spool) {
            (Ok(path), spool) => {
                if let Some(spool) = spool {
                    spool.discard();
                }
                if let Some(path) = failed_spool
                    && let Err(e) = unfinished::remove(&path)
                {
                    eprintln!("yawp: could not remove failed recording spool: {e}");
                }
                path.map_or_else(|| why.to_owned(), |path| self.kept(why, path))
            }
            // On a full disk the spool is the only copy left, so it stays.
            (Err(e), Some(spool)) => match spool.leave() {
                Ok(()) => left_behind(why, &e),
                Err(e) => format!("{why}. The end of the recording could not be kept ({e})"),
            },
            (Err(e), None) => {
                if let Some(path) = failed_spool {
                    if unfinished::is_recoverable(&path) {
                        left_behind_partial(why, &e)
                    } else {
                        let _ = unfinished::remove(&path);
                        format!("{why}. The recording could not be kept either ({e})")
                    }
                } else {
                    format!("{why}. The recording could not be kept either ({e})")
                }
            }
        }
    }

    fn kept(&self, why: &str, path: PathBuf) -> String {
        emit(self.events, Event::Kept(path));
        format!("{why}. The recording is kept, so you can try it again")
    }

    /// Decodes a kept recording with the model loaded now. Its text goes to
    /// history and the audio is deleted; if it fails again, the audio stays.
    fn retry(&mut self, path: &Path) {
        if self.live.is_some() {
            // Not a failure, which would show the running dictation as stopped.
            emit(
                self.events,
                Event::Notice("Finish the current dictation, then try again.".into()),
            );
            return;
        }
        let Some(l) = self.loaded.as_mut() else {
            emit(
                self.events,
                Event::Failed("No speech model is loaded to try the recording with.".into()),
            );
            return;
        };
        // Whatever the failed dictation had begun to clean is out of date.
        self.early = EarlyClean::default();
        let decoded = read_wav(path).map_err(|e| e.to_string()).and_then(|audio| {
            // Up to 30 s, decoding an offline clip whole avoids VAD cuts and seams
            // (matching Android's `retryUnfinished`).
            const MAX_WHOLE_RETRY: usize = SAMPLE_RATE as usize * 30;
            if !l.engine.is_streaming() && audio.len() <= MAX_WHOLE_RETRY {
                l.engine
                    .transcribe(&audio)
                    .map(|text| (text, audio.len()))
                    .map_err(|e| e.to_string())
            } else {
                let mut live = Live::begin(&mut l.detector);
                for piece in audio.chunks(SAMPLE_RATE as usize / 10) {
                    live.feed(&l.engine, &mut l.detector, piece);
                }
                live.finish(&l.engine, &mut l.detector)
                    .map(|text| (text, audio.len()))
                    .map_err(|e| e.to_string())
            }
        });
        let model = l.config.model.clone();
        let english = models::writes_english(&l.config.model, l.config.language.as_deref());
        let decoded = decoded.map(|(text, samples)| (self.polish(&text, english, None), samples));
        match decoded {
            Ok((text, samples)) => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "sample counts are far below 2^52"
                )]
                let seconds = samples as f32 / SAMPLE_RATE as f32;
                emit(
                    self.events,
                    Event::Finished {
                        text: text.trim().to_owned(),
                        seconds,
                        model,
                        outcome: Outcome::Recovered(path.to_owned()),
                    },
                );
            }
            Err(why) => emit(
                self.events,
                Event::Failed(format!(
                    "Trying the recording again failed ({why}). It is still kept."
                )),
            ),
        }
    }
}

fn tidy_text(
    raw: &str,
    words: &WordRules,
    english: bool,
    spoken_commands: bool,
    drop_fillers: bool,
) -> String {
    let after_commands = if spoken_commands {
        apply_spoken_commands(raw, drop_fillers)
    } else if drop_fillers {
        replace_words(raw, &FILLERS.map(|word| (word.into(), String::new())))
    } else {
        raw.to_owned()
    };
    let replaced = words.replacements.apply_multiline(&after_commands);
    if english {
        words.names.apply(&replaced)
    } else {
        replaced
    }
}

/// The message for a recording that is on disk but not yet as a WAV file.
fn left_behind(why: &str, e: &io::Error) -> String {
    format!(
        "{why}. The recording could not be saved yet ({e}); yawp tries again when it next starts"
    )
}

fn left_behind_partial(why: &str, e: &io::Error) -> String {
    format!(
        "{why}. Part of the recording could not be saved yet ({e}); yawp tries again when it next starts"
    )
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{Event, Failure, Outcome, Step, WordRules, decide, deliver, loudness, tidy_text};
    use yawp_core::SoundAlike;
    use yawp_ctl::Command;

    const READY: Result<(), String> = Ok(());

    fn no_model() -> Result<(), String> {
        Err("no model".into())
    }

    #[test]
    fn starting_without_a_model_is_shown_and_never_opens_the_mic() {
        for command in [Command::Start, Command::Toggle, Command::Note] {
            assert_eq!(
                decide(command, false, no_model()),
                Err(Failure::Shown("no model".into()))
            );
        }
        assert_eq!(
            decide(Command::Start, false, READY),
            Ok(Step::Record { note: false })
        );
        assert_eq!(
            decide(Command::Toggle, false, READY),
            Ok(Step::Record { note: false })
        );
    }

    #[test]
    fn repeated_or_stray_commands_fail_quietly_and_keep_the_recording() {
        assert!(matches!(
            decide(Command::Start, true, READY),
            Err(Failure::Quiet(_))
        ));
        assert!(matches!(
            decide(Command::Stop, false, READY),
            Err(Failure::Quiet(_))
        ));
        assert_eq!(decide(Command::Cancel, false, READY), Ok(Step::Nothing));
    }

    #[test]
    fn a_recording_ends_whether_or_not_a_model_is_still_loaded() {
        for ready in [READY, no_model()] {
            assert_eq!(
                decide(Command::Stop, true, ready.clone()),
                Ok(Step::Finish { note: false })
            );
            assert_eq!(
                decide(Command::Toggle, true, ready.clone()),
                Ok(Step::Finish { note: false })
            );
            assert_eq!(
                decide(Command::Cancel, true, ready.clone()),
                Ok(Step::Cancel)
            );
            assert_eq!(decide(Command::Show, true, ready), Ok(Step::Show));
        }
    }

    #[test]
    fn the_record_button_starts_a_note() {
        assert_eq!(
            decide(Command::Note, false, READY),
            Ok(Step::Record { note: true })
        );
    }

    #[test]
    fn the_record_button_never_types_into_yawps_own_window() {
        // Even a dictation started by the shortcut ends as a note when the
        // button stops it, and a model unloading meanwhile does not matter.
        for ready in [READY, no_model()] {
            assert_eq!(
                decide(Command::Note, true, ready),
                Ok(Step::Finish { note: true })
            );
        }
    }

    #[test]
    fn text_that_could_not_be_typed_still_reaches_the_app() {
        let (events, inbox) = async_channel::unbounded();
        let outcome = deliver("hello ", 1.5, "m".into(), &events, |_| {
            Err(io::Error::other("wtype is not installed"))
        });
        assert!(matches!(outcome, Err(Failure::Quiet(_))));
        assert_eq!(
            inbox.try_recv(),
            Ok(Event::Finished {
                text: "hello".into(),
                seconds: 1.5,
                model: "m".into(),
                outcome: Outcome::NotTyped("wtype is not installed".into()),
            })
        );
    }

    #[test]
    fn typed_text_reaches_the_app_without_an_error() {
        let (events, inbox) = async_channel::unbounded();
        assert_eq!(
            deliver("hi ", 0.5, "m".into(), &events, |_| Ok(())),
            Ok("typed")
        );
        assert!(matches!(
            inbox.try_recv(),
            Ok(Event::Finished {
                outcome: Outcome::Typed,
                ..
            })
        ));
    }

    #[test]
    fn quiet_speech_is_seen_and_room_noise_is_not() {
        assert_eq!(loudness(&[]), None);
        assert_eq!(loudness(&[0.0; 160]), None);
        assert_eq!(loudness(&[1.0; 160]), Some(1.0));
        // A laptop's microphone in a quiet room measured about -57 dBFS.
        assert_eq!(loudness(&[0.0014; 160]), Some(0.0));
        // Speech at -36 dBFS, a quiet microphone, reached 0.13 on the old scale.
        assert!(loudness(&[0.016; 160]).is_some_and(|level| level > 0.45 && level < 0.5));
    }

    /// A dictation whose microphone fails is kept, and trying it again gives
    /// its words. Needs an installed model and a 16 kHz speech recording, so it
    /// runs only on request:
    /// `YAWP_SPEECH=clip.wav cargo test -- --ignored kept_recording`.
    #[test]
    #[ignore = "needs an installed model and a speech recording"]
    fn a_kept_recording_is_kept_then_recovered() -> Result<(), String> {
        use std::sync::{Arc, Mutex};

        use super::{Config, Job, Transcriber};

        let speech = std::env::var("YAWP_SPEECH").map_err(|_| "YAWP_SPEECH names a 16 kHz WAV")?;
        let audio =
            yawp_core::read_wav(std::path::Path::new(&speech)).map_err(|e| e.to_string())?;
        let (events, inbox) = async_channel::unbounded();
        let availability = Arc::new(Mutex::new(Err(String::new())));
        let mut transcriber = Transcriber::new(
            &events,
            &availability,
            std::sync::mpsc::channel().0,
            super::paths::unfinished(),
        );
        transcriber.handle(Job::Configure(Config {
            model: "parakeet-110m".into(),
            language: None,
            threads: 4,
            pause_seconds: 0.4,
            vocabulary: Vec::new(),
        }));
        assert!(transcriber.loaded.is_some(), "model loads");
        transcriber.words.replacements =
            yawp_core::Replacements::new(&[("proprietor".into(), "owner".into())]);

        transcriber.handle(Job::Begin(1, std::sync::mpsc::channel().0));
        transcriber.handle(Job::Audio(audio));
        transcriber.handle(Job::Fault("device gone".into(), Arc::default()));
        let Err(failure) = transcriber.end() else {
            return Err("a faulted dictation must fail".into());
        };
        assert!(failure.contains("kept"), "{failure}");
        let kept = std::iter::from_fn(|| inbox.try_recv().ok())
            .find_map(|event| match event {
                Event::Kept(path) => Some(path),
                _ => None,
            })
            .ok_or("the audio is not kept")?;
        assert!(kept.exists());

        transcriber.handle(Job::Retry(kept.clone()));
        let (recovered, recovered_path) = std::iter::from_fn(|| inbox.try_recv().ok())
            .find_map(|event| match event {
                Event::Finished {
                    text,
                    outcome: Outcome::Recovered(path),
                    ..
                } => Some((text, path)),
                _ => None,
            })
            .ok_or("the retry gives no text")?;
        eprintln!("recovered: {recovered}");
        assert!(recovered.to_lowercase().contains("owner"), "{recovered}");
        assert_eq!(recovered_path, kept);
        assert!(
            kept.exists(),
            "the audio stays until App saves the text into history"
        );
        Ok(())
    }

    #[test]
    fn begin_after_failed_configure_reports_error_instead_of_silently_dropping_audio() {
        use std::sync::{Arc, Mutex, mpsc};

        use super::{Config, Job, Transcriber};

        let (events, _inbox) = async_channel::unbounded();
        let availability = Arc::new(Mutex::new(Ok(())));
        let mut transcriber = Transcriber::new(
            &events,
            &availability,
            std::sync::mpsc::channel().0,
            super::paths::unfinished(),
        );
        transcriber.handle(Job::Configure(Config {
            model: "../nonexistent".into(),
            language: None,
            threads: 2,
            pause_seconds: 0.4,
            vocabulary: Vec::new(),
        }));
        let (reply, started) = mpsc::channel();
        transcriber.handle(Job::Begin(1, reply));
        let res = started.try_recv();
        assert!(matches!(res, Ok(Err(_))), "expected begin to fail: {res:?}");
        assert!(transcriber.live.is_none());
    }

    #[test]
    fn a_recording_that_began_before_its_model_failed_is_stopped_and_kept() -> io::Result<()> {
        use std::sync::{Arc, Mutex, mpsc};

        use super::{Job, Order, Transcriber};

        let dir = std::env::temp_dir().join(format!("yawp-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (events, inbox) = async_channel::unbounded();
        let availability = Arc::new(Mutex::new(no_model()));
        let (orders, ordered) = mpsc::channel();
        let mut transcriber = Transcriber::new(&events, &availability, orders, Ok(dir.clone()));
        // The control thread has stopped waiting for the answer.
        transcriber.handle(Job::Begin(7, mpsc::channel().0));
        for _ in 0..3 {
            transcriber.handle(Job::Audio(vec![0.25; 16_000]));
        }
        assert!(matches!(ordered.try_recv(), Ok(Order::StopRecording(7))));
        assert!(ordered.try_recv().is_err(), "it is stopped once");
        let failure = transcriber.end().err().unwrap_or_default();
        assert!(
            failure.contains("no model") && failure.contains("kept"),
            "{failure}"
        );
        let Ok(Event::Kept(path)) = inbox.try_recv() else {
            return Err(io::Error::other("the audio is not kept"));
        };
        let audio = yawp_core::read_wav(&path).map_err(io::Error::other)?;
        assert_eq!(audio.len(), 48_000);
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn audio_that_cannot_be_saved_stays_in_its_spool() -> io::Result<()> {
        use std::sync::{Arc, Mutex, mpsc};

        use super::{Transcriber, unfinished};

        let dir = std::env::temp_dir().join(format!("yawp-full-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut spool = unfinished::Spool::start(&dir, 100)?;
        spool.append(&vec![0.25; 16_000])?;
        let (events, _inbox) = async_channel::unbounded();
        let availability = Arc::new(Mutex::new(READY));
        let full = Err(io::Error::other("no space left"));
        let transcriber = Transcriber::new(&events, &availability, mpsc::channel().0, full);
        let failure = transcriber.keep("it failed", &vec![0.25; 16_000], Some(spool), None);
        assert!(failure.contains("when it next starts"), "{failure}");
        assert_eq!(unfinished::recover_spools(&dir)?, 1);
        assert_eq!(unfinished::list(&dir)?.len(), 1);
        let mut failed = unfinished::Spool::start(&dir, 200)?;
        failed.append(&vec![0.25; 32_000])?;
        let failed_path = failed.close_without_deleting();
        let saved_transcriber =
            Transcriber::new(&events, &availability, mpsc::channel().0, Ok(dir.clone()));
        let saved_msg = saved_transcriber.keep(
            "it failed",
            &vec![0.25; 16_000],
            None,
            Some(failed_path.clone()),
        );
        assert!(saved_msg.contains("kept"), "{saved_msg}");
        assert!(!failed_path.exists());
        // Full-disk failure with a recoverable failed_spool reports partial audio honestly.
        let mut partial = unfinished::Spool::start(&dir, 300)?;
        partial.append(&vec![0.25; 32_000])?;
        let partial_path = partial.close_without_deleting();
        let partial_msg = transcriber.keep(
            "it failed",
            &vec![0.25; 16_000],
            None,
            Some(partial_path.clone()),
        );
        assert!(
            partial_msg.contains("Part of the recording"),
            "{partial_msg}"
        );
        assert!(partial_path.is_file());
        // Full-disk failure with a tiny (< 0.5 s) failed_spool does not promise recovery.
        let tiny_path = dir.join(".recording-400.pcm");
        std::fs::write(&tiny_path, vec![0u8; 64])?;
        let tiny_msg = transcriber.keep(
            "it failed",
            &vec![0.25; 16_000],
            None,
            Some(tiny_path.clone()),
        );
        assert!(tiny_msg.contains("could not be kept either"), "{tiny_msg}");
        assert!(!tiny_path.exists());
        // Refused dictation with both a new spool B and an earlier failed_spool A preserves A.
        let mut earlier = unfinished::Spool::start(&dir, 500)?;
        earlier.append(&vec![0.25; 32_000])?;
        let earlier_path = earlier.close_without_deleting();
        let mut later = unfinished::Spool::start(&dir, 501)?;
        later.append(&vec![0.25; 32_000])?;
        let mut refused =
            Transcriber::new(&events, &availability, mpsc::channel().0, Ok(dir.clone()));
        refused.refused = Some("model failed to load".into());
        refused.spool = Some(later);
        refused.failed_spool = Some(earlier_path.clone());
        let refused_err = refused.end().err().unwrap_or_default();
        assert!(refused_err.contains("earlier part"), "{refused_err}");
        assert!(earlier_path.is_file(), "earlier failed_spool must survive");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn an_automatic_stop_never_ends_a_later_recording() {
        use std::{
            cell::Cell,
            sync::{Arc, Mutex, mpsc},
        };

        use super::{Control, OpenMic, Order, capture::Microphone, serve};

        let (jobs, _inbox) = mpsc::channel();
        let (deliveries, delivered) = mpsc::channel();
        let (events, _shown) = async_channel::unbounded();
        let control = Control {
            jobs,
            deliveries,
            events,
            availability: Arc::new(Mutex::new(READY)),
            microphone: Arc::default(),
            for_page: Arc::default(),
            recordings: Cell::new(2),
        };
        let mut open = Some(OpenMic {
            number: 2,
            microphone: Microphone::closed(),
            note: false,
            state: Arc::default(),
            give_up: None,
        });
        serve(Order::StopRecording(1), &mut open, &control);
        assert!(open.is_some());
        serve(Order::StopRecording(2), &mut open, &control);
        assert!(open.is_none());
        assert!(delivered.try_recv().is_ok());
    }

    #[test]
    fn a_chosen_microphone_that_gives_no_sound_gives_way_to_the_default() {
        use std::{
            cell::Cell,
            sync::{Arc, Mutex, atomic::Ordering, mpsc},
            time::Instant,
        };

        use super::{
            Control, Event, MicrophoneState, OpenMic, capture::Microphone, leave_if_silent,
        };

        let (jobs, _inbox) = mpsc::channel();
        let (deliveries, _delivered) = mpsc::channel();
        let (events, told) = async_channel::unbounded();
        let control = Control {
            jobs,
            deliveries,
            events,
            availability: Arc::new(Mutex::new(READY)),
            microphone: Arc::default(),
            for_page: Arc::default(),
            recordings: Cell::new(1),
        };
        // What was heard, the default's name, whether it opens, whether it takes
        // over, and what the user is told.
        for (heard, default, opens, switches, notice) in [
            (false, "Laptop", true, true, Some("through Laptop")),
            (true, "Laptop", true, false, None),
            (
                false,
                "Earbuds",
                true,
                false,
                Some("also the system's default"),
            ),
            (false, "Laptop", false, false, Some("could not be opened")),
        ] {
            let mut microphone = Microphone::closed();
            microphone.name = Some("Earbuds".into());
            let state = Arc::<MicrophoneState>::default();
            state.heard.store(heard, Ordering::Release);
            let mut open = OpenMic {
                number: 1,
                microphone,
                note: false,
                state: Arc::clone(&state),
                give_up: Some(Instant::now()),
            };
            leave_if_silent(
                &mut open,
                &control,
                || Some(default.into()),
                |chosen| {
                    assert_eq!(chosen, None);
                    if opens {
                        Ok((Microphone::closed(), Arc::default()))
                    } else {
                        Err(cpal::Error::from(cpal::ErrorKind::DeviceNotAvailable))
                    }
                },
            );
            assert_eq!(open.microphone.name.is_none(), switches);
            // A late fault of the one that was left must not end the recording.
            assert_eq!(state.replaced.load(Ordering::Acquire), switches);
            assert!(!open.state.replaced.load(Ordering::Acquire));
            // Looked into once: an open microphone is not checked over and over.
            assert_eq!(open.patience(), None);
            let said = std::iter::from_fn(|| told.try_recv().ok()).find_map(|event| match event {
                Event::Notice(said) => Some(said),
                _ => None,
            });
            assert_eq!(said.is_some(), notice.is_some());
            assert!(
                said.unwrap_or_default()
                    .contains(notice.unwrap_or_default())
            );
        }
    }

    #[test]
    fn a_dictation_for_a_page_is_not_typed() {
        use std::{
            cell::Cell,
            sync::{
                Arc, Mutex,
                atomic::{AtomicBool, Ordering},
                mpsc,
            },
        };

        use super::{Control, Delivery, OpenMic, Order, capture::Microphone, serve};

        let (jobs, _inbox) = mpsc::channel();
        let (deliveries, delivered) = mpsc::channel();
        let (events, _shown) = async_channel::unbounded();
        let for_page = Arc::<AtomicBool>::default();
        let control = Control {
            jobs,
            deliveries,
            events,
            availability: Arc::new(Mutex::new(READY)),
            microphone: Arc::default(),
            for_page: Arc::clone(&for_page),
            recordings: Cell::new(1),
        };
        for expected in [false, true] {
            for_page.store(expected, Ordering::Release);
            let mut open = Some(OpenMic {
                number: 1,
                microphone: Microphone::closed(),
                note: false,
                state: Arc::default(),
                give_up: None,
            });
            serve(Order::StopRecording(1), &mut open, &control);
            assert!(matches!(
                delivered.try_recv(),
                Ok((_, Delivery::Dictation { note, .. })) if note == expected
            ));
        }
    }

    #[test]
    fn dictations_are_delivered_in_the_order_they_were_spoken() -> io::Result<()> {
        use std::{io::Read, os::unix::net::UnixStream, sync::mpsc, time::Instant};

        use super::{Delivery, deliver_in_order};

        let (events, shown) = async_channel::unbounded();
        let (queue, inbox) = mpsc::channel();
        let mut clients = Vec::new();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let (client, server) = UnixStream::pair()?;
            let (reply, text) = mpsc::channel();
            let delivery = Delivery::Dictation {
                text,
                stopped: Instant::now(),
                note: true,
            };
            assert!(queue.send((Some(server), delivery)).is_ok());
            clients.push(client);
            texts.push(reply);
        }
        drop(queue);
        // The second is ready before the first.
        for (reply, words) in texts.iter().zip(["first", "second"]).rev() {
            assert!(reply.send(Ok((words.into(), 16_000, "m".into()))).is_ok());
        }
        deliver_in_order(&inbox, &events);
        for words in ["first", "second"] {
            assert_eq!(shown.try_recv(), Ok(Event::Written));
            assert!(matches!(
                shown.try_recv(),
                Ok(Event::Finished { text, outcome: Outcome::Note, .. }) if text == words
            ));
        }
        for mut client in clients {
            let mut answer = String::new();
            client.read_to_string(&mut answer)?;
            assert_eq!(answer, "saved\n");
        }
        Ok(())
    }

    #[test]
    fn idle_and_slowloris_socket_clients_do_not_stall_cancel() -> io::Result<()> {
        use std::{
            io::{Read, Write},
            os::unix::net::{UnixListener, UnixStream},
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        use super::{Order, run_socket_server};

        let dir = std::env::temp_dir().join(format!("yawp-sock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let sock_path = dir.join("control.sock");
        let listener = UnixListener::bind(&sock_path)?;
        let (dispatch_tx, dispatch_rx) = mpsc::channel();

        thread::spawn(move || {
            run_socket_server(&listener, &dispatch_tx, Duration::from_millis(250));
        });
        thread::spawn(move || {
            for order in dispatch_rx {
                if let Order::Client(mut conn, cmd) = order {
                    let _ = conn.write_all(format!("{}\n", cmd.name()).as_bytes());
                }
            }
        });

        // Open 3 completely idle half-open sockets and 1 slowloris socket.
        let mut idle = Vec::new();
        for _ in 0..3 {
            idle.push(UnixStream::connect(&sock_path)?);
        }
        let mut slow = UnixStream::connect(&sock_path)?;
        let _ = slow.write_all(b"s");

        // Now send a real `cancel` command and verify it succeeds almost immediately.
        let started = Instant::now();
        let mut fast = UnixStream::connect(&sock_path)?;
        fast.set_read_timeout(Some(Duration::from_secs(1)))?;
        writeln!(fast, "cancel")?;
        let mut reply = String::new();
        fast.read_to_string(&mut reply)?;
        assert_eq!(reply, "cancel\n");
        assert!(
            started.elapsed() < Duration::from_millis(150),
            "cancel stalled for {:?}",
            started.elapsed()
        );

        drop(idle);
        drop(slow);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn exact_replacements_go_before_names_by_sound() {
        let words = WordRules {
            replacements: yawp_core::Replacements::new(&[("EAP".into(), "Yawp".into())]),
            names: SoundAlike::new(&["Yawp".into(), "Zerodha".into()]),
        };
        assert_eq!(
            tidy_text("I opened EAP at Zeroda", &words, true, true, false),
            "I opened Yawp at Zerodha"
        );
        // Non-English sessions still apply exact replacements, but skip English sound-alike.
        assert_eq!(
            tidy_text("I opened EAP at Zeroda", &words, false, true, false),
            "I opened Yawp at Zeroda"
        );
    }
}
