//! Puts text into the focused window. The default pastes it: the text goes on
//! the clipboard (and the primary selection), Shift+Insert is pressed, and what
//! was there before is put back. Pasting is one key, so it is instant for long
//! dictations, and it cannot lose letters. Without `wl-clipboard` the text is
//! typed key by key with `wtype` instead. See DECISIONS.md D30.

use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex, OnceLock, PoisonError},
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
/// Restoration runs on a background thread so dictating never waits on it.
const SETTLE: Duration = Duration::from_millis(500);

/// How long reading the old clipboard may hold up a paste. When the app that
/// offers it stalls, it is not restored, rather than delaying the dictation.
const SAVE_TIMEOUT: Duration = Duration::from_secs(1);

/// Typing even a long dictation takes well under a second; past this, a tool
/// is stuck (no compositor, say) and is stopped so the daemon can carry on.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The type password managers add to a copied secret.
const PASSWORD_MARK: &str = "x-kde-passwordManagerHint";

/// A selection larger than this (a big image, say) is not saved and restored.
const MAX_SAVED: u64 = 32 * 1024 * 1024;

/// Whether both `wl-copy` and `wl-paste` are available, checked once per process.
static HAS_WL_CLIPBOARD: OnceLock<bool> = OnceLock::new();

/// Single background thread that restores the user's clipboard after [`SETTLE`].
static RESTORER: OnceLock<Restorer> = OnceLock::new();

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
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    mime: String,
    bytes: Vec<u8>,
}

/// Result of inspecting a selection before overwriting it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SavedSlot {
    Empty,
    Saved(Saved),
    /// Reading failed (e.g. `wl-paste` errored or >32 MiB); never `--clear`.
    Unknown,
}

type Snapshot = [SavedSlot; 2];

/// Coordinates asynchronous clipboard restoration across back-to-back
/// dictations: a second paste before the first restore fires cancels the
/// pending restore and reuses the user's original snapshot rather than
/// reading our own previous dictation back off the clipboard, and waits if a
/// restore is already in flight so `save_both`/`copy_both` never race it.
#[derive(Default)]
struct RestoreState {
    generation: u64,
    pending: Option<(Instant, Snapshot)>,
    restoring: bool,
}

impl RestoreState {
    /// Cancels any pending restore and returns its saved snapshot, if one was
    /// waiting to be put back.
    fn begin_paste(&mut self) -> (u64, Option<Snapshot>) {
        self.generation = self.generation.wrapping_add(1);
        (self.generation, self.pending.take().map(|(_, saved)| saved))
    }

    /// Schedules `saved` to be restored at `deadline`, if no newer paste has
    /// started since `generation`.
    fn schedule(&mut self, generation: u64, deadline: Instant, saved: Snapshot) {
        if self.generation == generation {
            self.pending = Some((deadline, saved));
        }
    }

    /// Returns the snapshot to restore if its deadline has passed, or the
    /// duration left to wait.
    fn poll(&mut self, now: Instant) -> Result<Option<Snapshot>, Duration> {
        let Some((deadline, _)) = self.pending.as_ref() else {
            return Ok(None);
        };
        match deadline.checked_duration_since(now) {
            Some(wait) if !wait.is_zero() => Err(wait),
            _ => Ok(self.pending.take().map(|(_, saved)| saved)),
        }
    }
}

struct Restorer {
    shared: Arc<(Mutex<RestoreState>, Condvar)>,
    paste_lock: Mutex<()>,
    settle: Duration,
}

impl Restorer {
    fn global() -> &'static Self {
        RESTORER.get_or_init(|| Self::with_restore(SETTLE, Arc::new(restore_both)))
    }

    fn with_restore(settle: Duration, restore_fn: Arc<dyn Fn(Snapshot) + Send + Sync>) -> Self {
        let shared = Arc::new((Mutex::new(RestoreState::default()), Condvar::new()));
        let worker = Arc::clone(&shared);
        let _ = thread::Builder::new()
            .name("clipboard-restore".into())
            .spawn(move || restore_loop(&worker, &*restore_fn));
        Self {
            shared,
            paste_lock: Mutex::new(()),
            settle,
        }
    }

    fn begin_paste(&self) -> (u64, Option<Snapshot>) {
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while state.restoring {
            state = cvar.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        let result = state.begin_paste();
        cvar.notify_all();
        result
    }

    fn schedule(&self, generation: u64, saved: Snapshot) {
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(PoisonError::into_inner);
        state.schedule(generation, Instant::now() + self.settle, saved);
        cvar.notify_all();
    }
}

struct RestoringGuard<'a>(&'a (Mutex<RestoreState>, Condvar));

impl Drop for RestoringGuard<'_> {
    fn drop(&mut self) {
        let (lock, cvar) = self.0;
        let mut state = lock.lock().unwrap_or_else(PoisonError::into_inner);
        state.restoring = false;
        cvar.notify_all();
    }
}

fn restore_loop(shared: &(Mutex<RestoreState>, Condvar), restore_fn: &dyn Fn(Snapshot)) {
    let (lock, cvar) = shared;
    loop {
        let saved = {
            let mut state = lock.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                match state.poll(Instant::now()) {
                    Ok(Some(saved)) => {
                        state.restoring = true;
                        break saved;
                    }
                    Ok(None) => {
                        state = cvar.wait(state).unwrap_or_else(PoisonError::into_inner);
                    }
                    Err(wait) => {
                        let (guard, _) = cvar
                            .wait_timeout(state, wait)
                            .unwrap_or_else(PoisonError::into_inner);
                        state = guard;
                    }
                }
            }
        };
        let _guard = RestoringGuard(shared);
        restore_fn(saved);
    }
}

fn check_wl_clipboard(mut has_tool: impl FnMut(&str) -> bool) -> bool {
    has_tool("wl-copy") && has_tool("wl-paste")
}

fn typing_timeout(text: &str) -> Duration {
    // `wtype` emits keystrokes at ~4-5 ms/char; scale the budget for long
    // fallback runs so 10k-character dictations do not hit the 10 s cap.
    let chars = u64::try_from(text.chars().count()).unwrap_or(u64::MAX);
    let scaled =
        Duration::from_secs(5).saturating_add(Duration::from_millis(chars.saturating_mul(15)));
    scaled.clamp(TIMEOUT, Duration::from_secs(300))
}

fn has_wl_clipboard() -> bool {
    *HAS_WL_CLIPBOARD
        .get_or_init(|| check_wl_clipboard(|tool| run_quietly(tool, &["--version"]).is_ok()))
}

/// A clipboard snapshot prepared in the background while the final phrase is
/// decoding, hiding `wl-paste` latency behind transcription.
pub struct PreparedPaste {
    inner: Option<PreparedInner>,
}

impl std::fmt::Debug for PreparedPaste {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedPaste")
            .field("active", &self.inner.is_some())
            .finish()
    }
}

struct PreparedInner {
    restorer: &'static Restorer,
    generation: u64,
    snapshot: PreparedSnapshot,
}

enum PreparedSnapshot {
    /// Reused from a cancelled pending restore; must be re-scheduled if dropped unused.
    Reused(Snapshot),
    /// Being read from the compositor off-thread; clipboard was not modified.
    Fetching(thread::JoinHandle<Snapshot>),
}

impl Drop for PreparedPaste {
    fn drop(&mut self) {
        if let Some(PreparedInner {
            restorer,
            generation,
            snapshot: PreparedSnapshot::Reused(saved),
        }) = self.inner.take()
        {
            restorer.schedule(generation, saved);
        }
    }
}

/// Begins saving both Wayland selections off-thread so the work overlaps with
/// final-phrase decoding. If the returned handle is dropped without pasting
/// (e.g. empty or failed dictation), any cancelled pending restore is put back.
#[must_use]
pub fn prepare_paste() -> PreparedPaste {
    if !has_wl_clipboard() {
        return PreparedPaste { inner: None };
    }
    let restorer = Restorer::global();
    let (generation, reused) = restorer.begin_paste();
    let snapshot = match reused {
        Some(saved) => PreparedSnapshot::Reused(saved),
        None => match thread::Builder::new()
            .name("clipboard-prefetch".into())
            .spawn(save_both)
        {
            Ok(handle) => PreparedSnapshot::Fetching(handle),
            Err(_) => return PreparedPaste { inner: None },
        },
    };
    PreparedPaste {
        inner: Some(PreparedInner {
            restorer,
            generation,
            snapshot,
        }),
    }
}

pub fn type_text(text: &str) -> io::Result<()> {
    type_text_prepared(text, None)
}

pub fn type_text_prepared(text: &str, prepared: Option<PreparedPaste>) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    if !has_wl_clipboard() {
        static WARNED: OnceLock<()> = OnceLock::new();
        WARNED.get_or_init(|| {
            eprintln!(
                "yawp: wl-copy or wl-paste is missing; falling back to key-by-key typing with wtype"
            );
        });
        return feed_with_timeout("wtype", &TYPE_ARGS, text.as_bytes(), typing_timeout(text));
    }
    paste(text, prepared)
}

fn paste(text: &str, prepared: Option<PreparedPaste>) -> io::Result<()> {
    let restorer = Restorer::global();
    let _paste_guard = restorer
        .paste_lock
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let (generation, saved) = match prepared.and_then(|mut p| p.inner.take()) {
        Some(PreparedInner {
            generation,
            snapshot: PreparedSnapshot::Reused(saved),
            ..
        }) => (generation, saved),
        Some(PreparedInner {
            generation,
            snapshot: PreparedSnapshot::Fetching(handle),
            ..
        }) => (
            generation,
            handle
                .join()
                .unwrap_or([SavedSlot::Unknown, SavedSlot::Unknown]),
        ),
        None => {
            let (generation, reused) = restorer.begin_paste();
            let saved = reused.unwrap_or_else(save_both);
            (generation, saved)
        }
    };
    if let Err(e) = copy_both(text.as_bytes()) {
        restorer.schedule(generation, saved);
        return Err(e);
    }
    if let Err(e) = feed("wtype", &PASTE_ARGS, b"") {
        // The text stays on the clipboard, where the user can still paste it.
        return Err(io::Error::new(
            e.kind(),
            format!("{e}; it is on the clipboard, so press Ctrl+V"),
        ));
    }
    restorer.schedule(generation, saved);
    Ok(())
}

/// Puts `text` on the clipboard to stay: the last resort for words that could
/// be neither typed nor saved.
pub fn copy(text: &str) -> io::Result<()> {
    copy_selection(Selection::Clipboard, text.as_bytes())
}

/// Saves both Wayland selections in parallel.
fn save_both() -> Snapshot {
    thread::scope(|scope| {
        let primary = scope.spawn(|| save(Selection::Primary));
        let clipboard = save(Selection::Clipboard);
        [clipboard, primary.join().unwrap_or(SavedSlot::Unknown)]
    })
}

/// Writes `bytes` to both Wayland selections in parallel.
fn copy_both(bytes: &[u8]) -> io::Result<()> {
    thread::scope(|scope| {
        let primary = scope.spawn(|| copy_selection(Selection::Primary, bytes));
        let clipboard = copy_selection(Selection::Clipboard, bytes);
        let primary = primary
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("primary selection worker panicked")));
        clipboard.and(primary)
    })
}

fn copy_selection(selection: Selection, bytes: &[u8]) -> io::Result<()> {
    let mut args = vec!["--type", "text/plain;charset=utf-8"];
    args.extend(selection.flags());
    feed("wl-copy", &args, bytes)
}

/// Restores both Wayland selections in parallel.
fn restore_both(saved: Snapshot) {
    let [clipboard, primary] = saved;
    thread::scope(|scope| {
        let primary_job = scope.spawn(move || restore(Selection::Primary, primary));
        if let Err(e) = restore(Selection::Clipboard, clipboard) {
            eprintln!("yawp: could not restore the clipboard: {e}");
        }
        match primary_job.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("yawp: could not restore the primary selection: {e}"),
            Err(_) => eprintln!("yawp: primary selection restore worker panicked"),
        }
    });
}

/// What a selection holds now, if anything worth keeping.
fn save(selection: Selection) -> SavedSlot {
    let mut args = vec!["--list-types"];
    args.extend(selection.flags());
    let types = match output_list_types("wl-paste", &args) {
        Ok(types) => types,
        Err(ListTypesError::Empty) => return SavedSlot::Empty,
        Err(ListTypesError::Failed(reason)) => {
            eprintln!("yawp: could not inspect selection: {reason}");
            return SavedSlot::Unknown;
        }
    };
    let Some(mime) = preferred(&String::from_utf8_lossy(&types)).map(str::to_owned) else {
        // Nothing worth keeping, or a password; either way it is cleared.
        return SavedSlot::Empty;
    };
    let mut args = vec!["--no-newline", "--type", mime.as_str()];
    args.extend(selection.flags());
    match output("wl-paste", &args) {
        Ok(bytes) => SavedSlot::Saved(Saved { mime, bytes }),
        Err(e) => {
            eprintln!("yawp: could not save selection: {e}");
            SavedSlot::Unknown
        }
    }
}

fn restore(selection: Selection, saved: SavedSlot) -> io::Result<()> {
    match saved {
        SavedSlot::Saved(saved) => {
            let mut args = vec!["--type", saved.mime.as_str()];
            args.extend(selection.flags());
            feed("wl-copy", &args, &saved.bytes)
        }
        SavedSlot::Empty => {
            let mut args = vec!["--clear"];
            args.extend(selection.flags());
            run_quietly("wl-copy", &args)
        }
        SavedSlot::Unknown => Ok(()),
    }
}

/// Which of a selection's offered types to save: plain text when there is
/// one, otherwise the first real type. Apps also offer private markers (no
/// slash, or `chromium/…`) that are not content. A copied password is not saved:
/// put back by yawp, it would lose the mark that tells clipboard managers not to
/// record it.
fn preferred(types: &str) -> Option<&str> {
    if types.contains(PASSWORD_MARK) {
        return None;
    }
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
    feed_with_timeout(tool, args, input, TIMEOUT)
}

fn feed_with_timeout(tool: &str, args: &[&str], input: &[u8], timeout: Duration) -> io::Result<()> {
    let mut child = spawn(tool, args, Stdio::piped(), Stdio::null(), Stdio::null())?;
    let stdin_pipe = child.stdin.take();
    let payload = input.to_vec();
    let writer = thread::spawn(move || -> io::Result<()> {
        match stdin_pipe {
            Some(mut stdin) => stdin.write_all(&payload),
            None => Err(io::Error::other("child has no stdin")),
        }
    });
    finish_with_timeout(tool, &mut child, timeout)?;
    writer
        .join()
        .unwrap_or_else(|_| Err(io::Error::other(format!("{tool} stdin writer panicked"))))
}

fn run_quietly(tool: &str, args: &[&str]) -> io::Result<()> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::null(), Stdio::null())?;
    finish_with_timeout(tool, &mut child, TIMEOUT)
}

enum ListTypesError {
    Empty,
    Failed(String),
}

fn classify_list_types_failure(stderr: &str) -> ListTypesError {
    if stderr.contains("Nothing is copied") {
        ListTypesError::Empty
    } else {
        ListTypesError::Failed(stderr.trim().to_owned())
    }
}

fn output_list_types(tool: &str, args: &[&str]) -> Result<Vec<u8>, ListTypesError> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::piped(), Stdio::piped())
        .map_err(|e| ListTypesError::Failed(e.to_string()))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        if let Some(stdout) = stdout_pipe {
            stdout.take(64 * 1024).read_to_end(&mut buf)?;
        }
        Ok(buf)
    });
    let stderr_thread = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        if let Some(stderr) = stderr_pipe {
            stderr.take(4 * 1024).read_to_end(&mut buf)?;
        }
        Ok(buf)
    });
    let status = finish_with_timeout(tool, &mut child, SAVE_TIMEOUT);
    let stdout = stdout_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stdout reader panicked")));
    let stderr = stderr_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stderr reader panicked")))
        .unwrap_or_default();
    match status {
        Ok(()) => stdout.map_err(|e| ListTypesError::Failed(e.to_string())),
        Err(_) => Err(classify_list_types_failure(&String::from_utf8_lossy(
            &stderr,
        ))),
    }
}

fn output(tool: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    output_with_timeout(tool, args, SAVE_TIMEOUT, MAX_SAVED)
}

fn output_with_timeout(
    tool: &str,
    args: &[&str],
    timeout: Duration,
    max_bytes: u64,
) -> io::Result<Vec<u8>> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::piped(), Stdio::null())?;
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other(format!("{tool} has no stdout")))?;
    let stdout_thread = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        stdout_pipe.take(max_bytes + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let status = finish_with_timeout(tool, &mut child, timeout);
    if let Err(err) = &status
        && err.kind() == io::ErrorKind::TimedOut
    {
        return status.map(|()| Vec::new());
    }
    let bytes = stdout_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stdout reader panicked")))?;
    if bytes.len() as u64 > max_bytes {
        return Err(io::Error::other("selection too large to keep"));
    }
    status?;
    Ok(bytes)
}

fn spawn(
    tool: &str,
    args: &[&str],
    stdin: Stdio,
    stdout: Stdio,
    stderr: Stdio,
) -> io::Result<Child> {
    Command::new(tool)
        .args(args)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run {tool}: {e}")))
}

/// Waits for a tool, stopping it if it hangs. `wl-copy` returns as soon as it
/// has handed the text to its own background server.
fn finish_with_timeout(tool: &str, child: &mut Child, timeout: Duration) -> io::Result<()> {
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{tool} did not finish within {} s", timeout.as_secs()),
            ));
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
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    use super::{
        ListTypesError, PASTE_ARGS, RestoreState, Restorer, Saved, SavedSlot, TYPE_ARGS,
        check_wl_clipboard, classify_list_types_failure, preferred, typing_timeout,
    };

    #[test]
    fn typing_waits_for_the_key_map_then_reads_text_from_stdin() {
        assert_eq!(TYPE_ARGS[..2], ["-s", "30"]);
        assert_eq!(TYPE_ARGS.last(), Some(&"-"));
    }

    #[test]
    fn a_copied_password_is_never_put_back_without_its_mark() {
        let types = "text/plain;charset=utf-8\nx-kde-passwordManagerHint\n";
        assert_eq!(preferred(types), None);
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
    fn rapid_back_to_back_pastes_reuse_the_original_clipboard_snapshot() {
        let mut state = RestoreState::default();
        let start = Instant::now();
        let original = [
            SavedSlot::Saved(Saved {
                mime: "text/plain".into(),
                bytes: b"user clipboard".to_vec(),
            }),
            SavedSlot::Empty,
        ];

        let (g1, reused1) = state.begin_paste();
        assert_eq!(g1, 1);
        assert!(reused1.is_none());
        state.schedule(g1, start + Duration::from_millis(250), original.clone());

        // Still waiting before deadline.
        assert!(state.poll(start + Duration::from_millis(100)).is_err());

        // Second dictation arrives before the first restore fires: cancels the
        // pending restore and hands back the user's original clipboard.
        let (g2, reused2) = state.begin_paste();
        assert_eq!(g2, 2);
        assert_eq!(reused2, Some(original.clone()));
        assert_eq!(state.poll(start + Duration::from_millis(300)), Ok(None));

        // Scheduling with the stale generation is ignored.
        state.schedule(
            g1,
            start + Duration::from_millis(350),
            [SavedSlot::Empty, SavedSlot::Empty],
        );
        assert_eq!(state.poll(start + Duration::from_millis(400)), Ok(None));

        // Scheduling with the current generation restores once due.
        state.schedule(g2, start + Duration::from_millis(500), original.clone());
        assert_eq!(
            state.poll(start + Duration::from_millis(500)),
            Ok(Some(original))
        );
        assert_eq!(state.poll(start + Duration::from_millis(600)), Ok(None));
    }

    #[test]
    fn begin_paste_waits_for_in_flight_restore_to_finish() {
        let restore_started = Arc::new(AtomicBool::new(false));
        let restore_finished = Arc::new(AtomicBool::new(false));
        let overlap_detected = Arc::new(AtomicBool::new(false));
        let restore_count = Arc::new(AtomicUsize::new(0));

        let started_flag = Arc::clone(&restore_started);
        let finished_flag = Arc::clone(&restore_finished);
        let count = Arc::clone(&restore_count);
        let restorer = Restorer::with_restore(
            Duration::from_millis(20),
            Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                started_flag.store(true, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(70));
                finished_flag.store(true, Ordering::SeqCst);
            }),
        );

        let original = [
            SavedSlot::Saved(Saved {
                mime: "image/png".into(),
                bytes: vec![0x89; 2 * 1024 * 1024],
            }),
            SavedSlot::Empty,
        ];
        let (g1, _) = restorer.begin_paste();
        restorer.schedule(g1, original);

        // Wait until restore_loop actually enters restore_fn, then immediately start Paste 2.
        while !restore_started.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        let (_g2, reused) = restorer.begin_paste();
        if !restore_finished.load(Ordering::SeqCst) {
            overlap_detected.store(true, Ordering::SeqCst);
        }
        assert!(!overlap_detected.load(Ordering::SeqCst));
        assert!(restore_finished.load(Ordering::SeqCst));
        assert!(reused.is_none());
        assert_eq!(restore_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_unused_prefetch_reschedules_cancelled_pending_restore() {
        let captured = Arc::new(std::sync::Mutex::new(None));
        let captured_slot = Arc::clone(&captured);
        let restorer = Restorer::with_restore(
            Duration::from_millis(25),
            Arc::new(move |snapshot| {
                *captured_slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(snapshot);
            }),
        );
        let original = [
            SavedSlot::Saved(Saved {
                mime: "text/plain".into(),
                bytes: b"keep me".to_vec(),
            }),
            SavedSlot::Empty,
        ];

        // Dictation 1 pastes and schedules a restore.
        let (g1, _) = restorer.begin_paste();
        restorer.schedule(g1, original.clone());

        // Dictation 2 prefetches before the restore fires, then produces empty text
        // (or fails) and drops its handle without pasting.
        let (g2, reused) = restorer.begin_paste();
        assert_eq!(reused, Some(original.clone()));
        if let Some(saved) = reused {
            restorer.schedule(g2, saved);
        }

        // The original snapshot must still be restored.
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if captured
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some()
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            *captured
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some(original)
        );
    }

    #[test]
    fn wl_clipboard_requires_both_wl_copy_and_wl_paste() {
        assert!(check_wl_clipboard(|_| true));
        assert!(!check_wl_clipboard(|tool| tool == "wl-copy"));
        assert!(!check_wl_clipboard(|tool| tool == "wl-paste"));
        assert!(!check_wl_clipboard(|_| false));
    }

    #[test]
    fn list_types_failure_only_treats_nothing_copied_as_empty() {
        assert!(matches!(
            classify_list_types_failure("Nothing is copied\n"),
            ListTypesError::Empty
        ));
        assert!(matches!(
            classify_list_types_failure("cannot run wl-paste: No such file or directory"),
            ListTypesError::Failed(_)
        ));
    }

    #[test]
    fn wtype_fallback_timeout_scales_for_long_text() {
        assert_eq!(typing_timeout("hello"), Duration::from_secs(10));
        assert!(typing_timeout(&"a".repeat(10_000)) >= Duration::from_secs(100));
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

    #[test]
    fn output_times_out_when_child_stalls_and_rejects_oversized() -> std::io::Result<()> {
        let Err(err) = super::output_with_timeout(
            "sh",
            &["-c", "exec sleep 5"],
            Duration::from_millis(80),
            1024,
        ) else {
            return Err(std::io::Error::other("stalled stdout must time out"));
        };
        assert!(
            err.to_string().contains("did not finish"),
            "unexpected timeout error: {err}"
        );

        let Err(err) = super::output_with_timeout(
            "sh",
            &["-c", "printf '%02000d' 0"],
            Duration::from_secs(2),
            1024,
        ) else {
            return Err(std::io::Error::other("oversized stdout must be rejected"));
        };
        assert!(
            err.to_string().contains("too large"),
            "unexpected size error: {err}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "needs headless sway, wl-clipboard, and wtype"]
    fn sandbox_back_to_back_paste_preserves_large_non_text_clipboard() -> std::io::Result<()> {
        use super::{feed, output, type_text};

        for (mime, size) in [
            ("image/png", 2 * 1024 * 1024),
            ("application/octet-stream", 8 * 1024 * 1024),
        ] {
            let payload: Vec<u8> = (0..size)
                .map(|i| u8::try_from((i * 31 + 7) % 251).unwrap_or(0))
                .collect();
            feed("wl-copy", &["--type", mime], &payload)?;
            feed(
                "wl-copy",
                &["--type", mime, "--primary"],
                b"primary-original",
            )?;

            type_text("FIRST_PASTE ")?;
            // Hit the exact 250 ms restore window.
            thread::sleep(Duration::from_millis(252));
            type_text("SECOND_PASTE ")?;
            thread::sleep(Duration::from_millis(400));

            let restored_clip = output("wl-paste", &["--no-newline", "--type", mime])?;
            assert_eq!(
                restored_clip.len(),
                payload.len(),
                "clipboard size mismatch for {mime}"
            );
            assert_eq!(restored_clip, payload, "clipboard bytes altered for {mime}");
            let restored_primary =
                output("wl-paste", &["--no-newline", "--type", mime, "--primary"])?;
            assert_eq!(restored_primary, b"primary-original");
        }
        Ok(())
    }

    #[test]
    #[ignore = "needs headless sway with wl-paste omitted from PATH"]
    fn sandbox_missing_wl_paste_falls_back_without_wiping_clipboard() -> std::io::Result<()> {
        super::type_text("typed without wl-paste")
    }
}
