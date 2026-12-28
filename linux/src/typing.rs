//! Puts text into the focused window. The default pastes it: the text goes on
//! the clipboard (and the primary selection), Shift+Insert is pressed, and what
//! was there before is put back. Pasting is one key, so it is instant for long
//! dictations, and it cannot lose letters. See DECISIONS.md D30 and D93.
//!
//! Backends are chosen cleanly from the live desktop session:
//! - Wayland with virtual-keyboard (`Hyprland`, `Sway`, `Niri`, `COSMIC`, …): `wl-clipboard` + `wtype`
//! - Wayland without virtual-keyboard (`GNOME`, `KDE Plasma`): XDG `RemoteDesktop` (+ `Clipboard`) portal
//! - X11 (`Linux Mint`, `Xfce`, `MATE`, `i3`, …): `xclip` + `xdotool`

use std::{
    env,
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

use crate::portal;

/// Active display session kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Wayland,
    X11,
    None,
}

/// Broad desktop family used for backend nuances and Shortcut instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Hyprland,
    Sway,
    Gnome,
    Kde,
    Cinnamon,
    Xfce,
    I3,
    Cosmic,
    Other,
}

pub fn current_session() -> Session {
    detect_session(
        env::var("WAYLAND_DISPLAY").ok().as_deref(),
        env::var("DISPLAY").ok().as_deref(),
    )
}

fn detect_session(wayland_display: Option<&str>, x11_display: Option<&str>) -> Session {
    if wayland_display.is_some_and(|v| !v.is_empty()) {
        Session::Wayland
    } else if x11_display.is_some_and(|v| !v.is_empty()) {
        Session::X11
    } else {
        Session::None
    }
}

pub fn desktop_family() -> Desktop {
    detect_desktop(
        env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().as_deref(),
        env::var("SWAYSOCK").ok().as_deref(),
    )
}

fn detect_desktop(
    xdg_current_desktop: Option<&str>,
    hyprland_sig: Option<&str>,
    sway_sock: Option<&str>,
) -> Desktop {
    if hyprland_sig.is_some_and(|v| !v.is_empty()) {
        return Desktop::Hyprland;
    }
    if sway_sock.is_some_and(|v| !v.is_empty()) {
        return Desktop::Sway;
    }
    let Some(raw) = xdg_current_desktop else {
        return Desktop::Other;
    };
    for part in raw.split(':') {
        let lower = part.trim().to_ascii_lowercase();
        match lower.as_str() {
            "hyprland" => return Desktop::Hyprland,
            "sway" => return Desktop::Sway,
            "gnome" | "ubuntu" | "ubuntu-wayland" | "ubuntu-xorg" => return Desktop::Gnome,
            "kde" | "plasma" => return Desktop::Kde,
            "x-cinnamon" | "cinnamon" => return Desktop::Cinnamon,
            "xfce" => return Desktop::Xfce,
            "i3" => return Desktop::I3,
            "cosmic" => return Desktop::Cosmic,
            _ => {}
        }
    }
    Desktop::Other
}

/// `wtype` creates a new virtual keyboard each run, and the focused app must
/// load its key map before the first key arrives, or that key is lost (seen
/// with GTK 4 apps). Pausing 30 ms first fixed it; see LEARNINGS.md.
const TYPE_ARGS: [&str; 3] = ["-s", "30", "-"];

/// Shift+Insert pastes in GTK, Qt, browsers and Electron apps, and in
/// terminals, where it pastes the primary selection; both are set.
const PASTE_ARGS: [&str; 8] = ["-s", "30", "-M", "shift", "-k", "Insert", "-m", "shift"];

/// X11 paste via `xdotool`; `--clearmodifiers` prevents a slowly released
/// shortcut modifier from turning Shift+Insert into a no-op.
const X11_PASTE_ARGS: [&str; 3] = ["key", "--clearmodifiers", "Shift+Insert"];
const X11_TYPE_ARGS: [&str; 6] = ["type", "--clearmodifiers", "--delay", "0", "--file", "-"];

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
/// Whether `wtype` works on this Wayland compositor (`zwp_virtual_keyboard_v1`).
static HAS_WTYPE: OnceLock<bool> = OnceLock::new();
/// Whether `xclip` is available (for X11 sessions).
static HAS_XCLIP: OnceLock<bool> = OnceLock::new();
/// Whether `xdotool` is available (for X11 sessions).
static HAS_XDOTOOL: OnceLock<bool> = OnceLock::new();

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

    fn x11_name(self) -> &'static str {
        match self {
            Self::Clipboard => "clipboard",
            Self::Primary => "primary",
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

fn has_wtype() -> bool {
    *HAS_WTYPE.get_or_init(|| {
        // `wtype ""` exits 0 on compositors offering zwp_virtual_keyboard_v1
        // without emitting keys, and exits non-zero on GNOME / KDE.
        run_with_timeout("wtype", &[""], Duration::from_secs(2)).is_ok()
    })
}

/// Whether the Wayland compositor supports `wtype` (`zwp_virtual_keyboard_v1`).
pub fn uses_virtual_keyboard() -> bool {
    current_session() == Session::Wayland && has_wtype()
}

fn has_xclip() -> bool {
    *HAS_XCLIP.get_or_init(|| run_quietly("xclip", &["-version"]).is_ok())
}

fn has_xdotool() -> bool {
    *HAS_XDOTOOL.get_or_init(|| run_quietly("xdotool", &["--version"]).is_ok())
}

pub fn type_text(text: &str) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    match current_session() {
        Session::X11 => type_text_x11(text),
        Session::Wayland | Session::None => type_text_wayland(text),
    }
}

fn type_text_wayland(text: &str) -> io::Result<()> {
    // 1. Native wlroots / virtual-keyboard path (Hyprland, Sway, Niri, COSMIC, ...).
    if has_wtype() {
        if !has_wl_clipboard() {
            static WARNED: OnceLock<()> = OnceLock::new();
            WARNED.get_or_init(|| {
                eprintln!(
                    "yawp: wl-copy or wl-paste is missing; falling back to key-by-key typing with wtype"
                );
            });
            return feed_with_timeout("wtype", &TYPE_ARGS, text.as_bytes(), typing_timeout(text));
        }
        return paste_wayland(text, || feed("wtype", &PASTE_ARGS, b""));
    }

    // 2. Wayland desktops without virtual-keyboard (GNOME, KDE Plasma): use the
    //    XDG RemoteDesktop (+ Clipboard) portal.
    if portal::remote_desktop_available() {
        // GNOME Mutter lacks wlr-data-control, so wl-copy steals focus; prefer the
        // portal's Clipboard API there (or whenever wl-clipboard is absent).
        let use_portal_clipboard = desktop_family() == Desktop::Gnome || !has_wl_clipboard();
        if use_portal_clipboard {
            match portal::paste_via_portal(text, true) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Unsupported && has_wl_clipboard() => {
                    // Portal supports keyboard injection but not Clipboard (e.g. older desktop);
                    // fall back to wl-clipboard + portal Shift+Insert.
                    return paste_wayland(text, portal::press_shift_insert);
                }
                Err(e) => {
                    if has_wl_clipboard() {
                        let _ = copy_selection(Selection::Clipboard, text.as_bytes());
                        return Err(io::Error::new(
                            e.kind(),
                            format!("{e}; it is on the clipboard, so press Ctrl+V"),
                        ));
                    }
                    return Err(e);
                }
            }
        }
        // On KDE Plasma 6, wl-clipboard works cleanly without stealing focus and
        // sets both CLIPBOARD and PRIMARY (so Konsole / terminals paste cleanly too).
        return paste_wayland(text, portal::press_shift_insert);
    }

    // 3. Last resort: leave text on the clipboard if wl-clipboard is installed.
    if has_wl_clipboard() {
        copy_both(text.as_bytes())?;
        return Err(io::Error::other(
            "this desktop does not allow automatic pasting; it is on the clipboard, so press Ctrl+V",
        ));
    }
    feed_with_timeout("wtype", &TYPE_ARGS, text.as_bytes(), typing_timeout(text))
}

fn paste_wayland(text: &str, trigger_paste: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let restorer = Restorer::global();
    let _paste_guard = restorer
        .paste_lock
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // Saved only now, not when the dictation stopped: what the user copied while
    // the words were being written must survive too.
    let (generation, pending) = restorer.begin_paste();
    let saved = pending.unwrap_or_else(save_both);
    if let Err(e) = copy_both(text.as_bytes()) {
        restorer.schedule(generation, saved);
        return Err(e);
    }
    if let Err(e) = trigger_paste() {
        // The text stays on the clipboard, where the user can still paste it.
        return Err(io::Error::new(
            e.kind(),
            format!("{e}; it is on the clipboard, so press Ctrl+V"),
        ));
    }
    restorer.schedule(generation, saved);
    Ok(())
}

fn type_text_x11(text: &str) -> io::Result<()> {
    if !has_xclip() {
        if has_xdotool() {
            return feed_with_timeout(
                "xdotool",
                &X11_TYPE_ARGS,
                text.as_bytes(),
                typing_timeout(text),
            );
        }
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "install xclip and xdotool so yawp can paste on X11",
        ));
    }
    let restorer = Restorer::global();
    let _paste_guard = restorer
        .paste_lock
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let (generation, pending) = restorer.begin_paste();
    let saved = pending.unwrap_or_else(save_both_x11);
    if let Err(e) = copy_both_x11(text.as_bytes()) {
        restorer.schedule(generation, saved);
        return Err(e);
    }
    if let Err(e) = run_quietly("xdotool", &X11_PASTE_ARGS) {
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
    // A restore still due from the last paste would replace it.
    drop(Restorer::global().begin_paste());
    match current_session() {
        Session::X11 => copy_selection_x11(Selection::Clipboard, text.as_bytes()),
        Session::Wayland | Session::None => {
            if portal::copy_via_portal_if_open(text).is_ok() {
                return Ok(());
            }
            copy_selection(Selection::Clipboard, text.as_bytes())
        }
    }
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

/// Restores both selections in parallel for the active session.
fn restore_both(saved: Snapshot) {
    if current_session() == Session::X11 {
        restore_both_x11(saved);
        return;
    }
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

fn save_both_x11() -> Snapshot {
    thread::scope(|scope| {
        let primary = scope.spawn(|| save_x11(Selection::Primary));
        let clipboard = save_x11(Selection::Clipboard);
        [clipboard, primary.join().unwrap_or(SavedSlot::Unknown)]
    })
}

fn copy_both_x11(bytes: &[u8]) -> io::Result<()> {
    thread::scope(|scope| {
        let primary = scope.spawn(|| copy_selection_x11(Selection::Primary, bytes));
        let clipboard = copy_selection_x11(Selection::Clipboard, bytes);
        let primary = primary
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("primary selection worker panicked")));
        clipboard.and(primary)
    })
}

fn copy_selection_x11(selection: Selection, bytes: &[u8]) -> io::Result<()> {
    // Omitting `-t` lets `xclip` serve UTF8_STRING, STRING and TEXT to any X11 client.
    feed("xclip", &["-selection", selection.x11_name(), "-i"], bytes)
}

fn restore_both_x11(saved: Snapshot) {
    let [clipboard, primary] = saved;
    thread::scope(|scope| {
        let primary_job = scope.spawn(move || restore_x11(Selection::Primary, primary));
        if let Err(e) = restore_x11(Selection::Clipboard, clipboard) {
            eprintln!("yawp: could not restore the X11 clipboard: {e}");
        }
        match primary_job.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("yawp: could not restore the X11 primary selection: {e}"),
            Err(_) => eprintln!("yawp: X11 primary selection restore worker panicked"),
        }
    });
}

fn save_x11(selection: Selection) -> SavedSlot {
    let args = ["-selection", selection.x11_name(), "-o", "-t", "TARGETS"];
    let types = match output_list_types_x11("xclip", &args) {
        Ok(types) => types,
        Err(ListTypesError::Empty) => return SavedSlot::Empty,
        Err(ListTypesError::Failed(reason)) => {
            eprintln!("yawp: could not inspect X11 selection: {reason}");
            return SavedSlot::Unknown;
        }
    };
    let Some(target) = preferred_x11(&String::from_utf8_lossy(&types)).map(str::to_owned) else {
        return SavedSlot::Empty;
    };
    let read_args = [
        "-selection",
        selection.x11_name(),
        "-o",
        "-t",
        target.as_str(),
    ];
    match output("xclip", &read_args) {
        Ok(bytes) => SavedSlot::Saved(Saved {
            mime: target,
            bytes,
        }),
        Err(e) => {
            eprintln!("yawp: could not save X11 selection: {e}");
            SavedSlot::Unknown
        }
    }
}

fn restore_x11(selection: Selection, saved: SavedSlot) -> io::Result<()> {
    match saved {
        SavedSlot::Saved(saved) => {
            if matches!(
                saved.mime.as_str(),
                "UTF8_STRING" | "STRING" | "text/plain;charset=utf-8" | "text/plain"
            ) {
                copy_selection_x11(selection, &saved.bytes)
            } else {
                feed(
                    "xclip",
                    &["-selection", selection.x11_name(), "-i", "-t", &saved.mime],
                    &saved.bytes,
                )
            }
        }
        SavedSlot::Empty => copy_selection_x11(selection, b""),
        SavedSlot::Unknown => Ok(()),
    }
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

/// Public alias shared with `portal.rs` so Wayland clipboard MIME selection and
/// password-manager exclusion stay identical across backends.
pub fn preferred_mime(types: &str) -> Option<&str> {
    preferred(types)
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

/// X11 selection target picker: classic X11 tools (including `xclip` itself)
/// advertise `UTF8_STRING` / `STRING` without a slash alongside MIME targets.
fn preferred_x11(targets: &str) -> Option<&str> {
    if targets.contains(PASSWORD_MARK) {
        return None;
    }
    let all: Vec<&str> = targets
        .lines()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    for wanted in [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ] {
        if all.contains(&wanted) {
            return Some(wanted);
        }
    }
    all.into_iter()
        .find(|t| t.contains('/') && !t.starts_with("chromium/"))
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
    run_with_timeout(tool, args, TIMEOUT)
}

fn run_with_timeout(tool: &str, args: &[&str], timeout: Duration) -> io::Result<()> {
    let mut child = spawn(tool, args, Stdio::null(), Stdio::null(), Stdio::null())?;
    finish_with_timeout(tool, &mut child, timeout)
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

fn classify_x11_targets_failure(stderr: &str) -> ListTypesError {
    if stderr.contains("target TARGETS not available")
        || stderr.contains("Can't convert")
        || stderr.contains("Nothing is copied")
    {
        ListTypesError::Empty
    } else {
        ListTypesError::Failed(stderr.trim().to_owned())
    }
}

fn output_list_types(tool: &str, args: &[&str]) -> Result<Vec<u8>, ListTypesError> {
    output_list_types_with(tool, args, classify_list_types_failure)
}

fn output_list_types_x11(tool: &str, args: &[&str]) -> Result<Vec<u8>, ListTypesError> {
    output_list_types_with(tool, args, classify_x11_targets_failure)
}

fn output_list_types_with(
    tool: &str,
    args: &[&str],
    classify: fn(&str) -> ListTypesError,
) -> Result<Vec<u8>, ListTypesError> {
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
        Err(_) => Err(classify(&String::from_utf8_lossy(&stderr))),
    }
}

fn output(tool: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    output_with_timeout(tool, args, SAVE_TIMEOUT, MAX_SAVED)
}

/// What a tool prints, stopping it if it hangs.
pub fn output_with_timeout(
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
        Desktop, ListTypesError, PASTE_ARGS, RestoreState, Restorer, Saved, SavedSlot, Session,
        TYPE_ARGS, X11_PASTE_ARGS, check_wl_clipboard, classify_list_types_failure,
        classify_x11_targets_failure, detect_desktop, detect_session, preferred, preferred_x11,
        typing_timeout,
    };

    #[test]
    fn detects_wayland_x11_and_headless_sessions() {
        assert_eq!(
            detect_session(Some("wayland-0"), Some(":0")),
            Session::Wayland
        );
        assert_eq!(detect_session(Some(""), Some(":0")), Session::X11);
        assert_eq!(detect_session(None, Some(":99")), Session::X11);
        assert_eq!(detect_session(None, None), Session::None);
    }

    #[test]
    fn detects_desktop_family_across_distros() {
        assert_eq!(
            detect_desktop(Some("ubuntu:GNOME"), None, None),
            Desktop::Gnome
        );
        assert_eq!(detect_desktop(Some("KDE"), None, None), Desktop::Kde);
        assert_eq!(
            detect_desktop(Some("X-Cinnamon"), None, None),
            Desktop::Cinnamon
        );
        assert_eq!(detect_desktop(Some("XFCE"), None, None), Desktop::Xfce);
        assert_eq!(detect_desktop(Some("COSMIC"), None, None), Desktop::Cosmic);
        assert_eq!(detect_desktop(None, Some("abc"), None), Desktop::Hyprland);
        assert_eq!(
            detect_desktop(None, None, Some("/run/sway.sock")),
            Desktop::Sway
        );
    }

    #[test]
    fn x11_target_picker_handles_utf8_string_and_passwords() {
        assert_eq!(
            preferred_x11("TARGETS\nSTRING\nUTF8_STRING\n"),
            Some("UTF8_STRING")
        );
        assert_eq!(
            preferred_x11("TARGETS\nUTF8_STRING\nx-kde-passwordManagerHint\n"),
            None
        );
        assert_eq!(preferred_x11("TARGETS\nimage/png\n"), Some("image/png"));
        assert_eq!(X11_PASTE_ARGS, ["key", "--clearmodifiers", "Shift+Insert"]);
        assert!(matches!(
            classify_x11_targets_failure("Error: target TARGETS not available\n"),
            ListTypesError::Empty
        ));
        assert!(matches!(
            classify_x11_targets_failure("Error: Can't open display: :99\n"),
            ListTypesError::Failed(_)
        ));
    }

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
            // Hit the middle of the restore window so the second paste reuses the original snapshot.
            thread::sleep(Duration::from_millis(252));
            type_text("SECOND_PASTE ")?;
            thread::sleep(Duration::from_millis(750));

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

    #[test]
    #[ignore = "needs Xvfb, xclip, and xdotool (DISPLAY set, WAYLAND_DISPLAY unset)"]
    fn sandbox_x11_paste_sets_and_restores_clipboards_and_skips_passwords() -> std::io::Result<()> {
        use super::{feed, output, type_text};

        assert_eq!(super::current_session(), Session::X11);
        feed("xclip", &["-selection", "clipboard", "-i"], b"before-clip")?;
        feed("xclip", &["-selection", "primary", "-i"], b"before-primary")?;

        type_text("Hello Ubuntu X11 — café ")?;
        // Immediately after pasting, the dictated text is on both selections.
        let during_clip = output("xclip", &["-selection", "clipboard", "-o"])?;
        assert_eq!(during_clip, "Hello Ubuntu X11 — café ".as_bytes());
        let during_primary = output("xclip", &["-selection", "primary", "-o"])?;
        assert_eq!(during_primary, "Hello Ubuntu X11 — café ".as_bytes());

        // After SETTLE (500 ms), both selections are restored to what was there before.
        thread::sleep(Duration::from_millis(750));
        let restored_clip = output("xclip", &["-selection", "clipboard", "-o"])?;
        assert_eq!(restored_clip, b"before-clip");
        let restored_primary = output("xclip", &["-selection", "primary", "-o"])?;
        assert_eq!(restored_primary, b"before-primary");
        Ok(())
    }
}
