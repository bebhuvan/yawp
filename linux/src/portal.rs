//! XDG Desktop Portal integration over `gio::DBusConnection` (no extra crates,
//! no `unsafe`, no root daemon).
//!
//! Two portals are used, each lazily and only where the desktop provides it:
//! - **`RemoteDesktop` + `Clipboard`** for pasting (`Shift+Insert`) on Wayland
//!   compositors that do not expose `zwp_virtual_keyboard_v1` (GNOME, KDE Plasma).
//! - **`GlobalShortcuts`** for native hold-to-talk (`Activated`/`Deactivated`)
//!   and tap-to-toggle (`Activated`) hotkeys on GNOME 48+, KDE Plasma 6, and
//!   Hyprland.

use std::{
    cell::{Cell, RefCell},
    fmt,
    fs::File,
    io::{self, Read, Write},
    rc::Rc,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use gtk::{
    gio::{self, prelude::*},
    glib::{
        self,
        variant::{Handle, ObjectPath},
    },
};
use yawp_ctl::Command;

use crate::{app::APP_ID, paths, save, typing};

const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const REGISTRY_IFACE: &str = "org.freedesktop.host.portal.Registry";
const REMOTE_DESKTOP_IFACE: &str = "org.freedesktop.portal.RemoteDesktop";
const CLIPBOARD_IFACE: &str = "org.freedesktop.portal.Clipboard";
const GLOBAL_SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
const SESSION_IFACE: &str = "org.freedesktop.portal.Session";
const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";

/// Bit 0 of `RemoteDesktop.AvailableDeviceTypes`: keyboard input.
const DEVICE_KEYBOARD: u32 = 1;
/// `persist_mode = 2`: persist permission across restarts via rolling `restore_token`.
const PERSIST_UNTIL_REVOKED: u32 = 2;

/// X11 keysyms used by `RemoteDesktop.NotifyKeyboardKeysym`.
const XK_SHIFT_L: i32 = 0xffe1;
const XK_INSERT: i32 = 0xff63;

/// Timeouts for portal D-Bus requests and FD transfers.
const CALL_TIMEOUT_MS: i32 = 5_000;
const INTERACTIVE_WAIT: Duration = Duration::from_secs(60);
const SILENT_WAIT: Duration = Duration::from_secs(3);
const FD_IO_TIMEOUT: Duration = Duration::from_secs(2);
const CLIPBOARD_READ_LIMIT: u64 = 32 * 1024 * 1024;
const CLIPBOARD_SETTLE: Duration = Duration::from_millis(500);

/// Shortcut identifiers exposed through `org.freedesktop.portal.GlobalShortcuts`.
pub const SHORTCUT_HOLD: &str = "hold";
pub const SHORTCUT_TOGGLE: &str = "toggle";
pub const SHORTCUT_NOTE: &str = "note";
pub const SHORTCUT_CANCEL: &str = "cancel";

const SHORTCUT_SPECS: [(&str, &str, &str); 4] = [
    (SHORTCUT_HOLD, "Hold to talk", "F9"),
    (SHORTCUT_TOGGLE, "Press to start, press to stop", ""),
    (SHORTCUT_NOTE, "Record a note", ""),
    (SHORTCUT_CANCEL, "Cancel dictation", ""),
];

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);
static REGISTERED_APP: OnceLock<()> = OnceLock::new();

fn next_token(prefix: &str) -> String {
    let n = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("yawp_{prefix}_{}_{n}", std::process::id())
}

/// Builds the predictable request object path defined by the XDG Desktop Portal spec,
/// so the `Response` signal can be subscribed to *before* the D-Bus call is sent.
fn request_path(unique_name: &str, handle_token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{handle_token}")
}

/// Registers `APP_ID` with `org.freedesktop.host.portal.Registry` once per process.
/// Must be called BEFORE GTK4/libadwaita touches `org.freedesktop.portal.Settings`
/// on the shared session D-Bus connection (`app::run`), otherwise portals >= 1.18
/// reject late registration with "Registered too late".
pub fn register_host_app_early() {
    if let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        register_host_app(&conn);
    }
}

fn register_host_app(conn: &gio::DBusConnection) {
    REGISTERED_APP.get_or_init(|| {
        let params = build_registry_register_params(APP_ID);
        let _ = conn.call_sync(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            REGISTRY_IFACE,
            "Register",
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        );
    });
}

fn dbus_u32_property(conn: &gio::DBusConnection, iface: &str, prop: &str) -> Option<u32> {
    let params = (iface, prop).to_variant();
    let reply = conn
        .call_sync(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            PROPERTIES_IFACE,
            "Get",
            Some(&params),
            Some(glib::VariantTy::new("(v)").ok()?),
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let (boxed,): (glib::Variant,) = reply.get()?;
    boxed.get::<u32>()
}

// =============================================================================
// Typed D-Bus parameter builders (unit-tested against official portal XML)
// =============================================================================

fn build_registry_register_params(app_id: &str) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    (app_id, &opts).to_variant()
}

fn build_create_session_params(handle_token: &str, session_token: &str) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    opts.insert("handle_token", handle_token);
    opts.insert("session_handle_token", session_token);
    (&opts,).to_variant()
}

fn build_select_devices_params(
    session_obj: &ObjectPath,
    handle_token: &str,
    saved_token: Option<&str>,
) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    opts.insert("handle_token", handle_token);
    opts.insert("types", DEVICE_KEYBOARD);
    opts.insert("persist_mode", PERSIST_UNTIL_REVOKED);
    if let Some(token) = saved_token {
        opts.insert("restore_token", token);
    }
    (session_obj, &opts).to_variant()
}

fn build_request_clipboard_params(session_obj: &ObjectPath) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    (session_obj, &opts).to_variant()
}

fn build_start_params(
    session_obj: &ObjectPath,
    parent_window: &str,
    handle_token: &str,
) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    opts.insert("handle_token", handle_token);
    (session_obj, parent_window, &opts).to_variant()
}

fn build_set_selection_params(session_obj: &ObjectPath, mimes: &[String]) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    opts.insert("mime_types", mimes);
    (session_obj, &opts).to_variant()
}

fn build_selection_write_params(session_obj: &ObjectPath, serial: u32) -> glib::Variant {
    (session_obj, serial).to_variant()
}

fn build_selection_write_done_params(
    session_obj: &ObjectPath,
    serial: u32,
    success: bool,
) -> glib::Variant {
    (session_obj, serial, success).to_variant()
}

fn build_selection_read_params(session_obj: &ObjectPath, mime: &str) -> glib::Variant {
    (session_obj, mime).to_variant()
}

fn build_notify_keysym_params(
    session_obj: &ObjectPath,
    keysym: i32,
    pressed: u32,
) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    (session_obj, &opts, keysym, pressed).to_variant()
}

fn build_list_shortcuts_params(session_obj: &ObjectPath, handle_token: &str) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    opts.insert("handle_token", handle_token);
    (session_obj, &opts).to_variant()
}

fn build_configure_shortcuts_params(
    session_obj: &ObjectPath,
    parent_window: &str,
) -> glib::Variant {
    let opts = glib::VariantDict::new(None);
    (session_obj, parent_window, &opts).to_variant()
}

fn build_bind_shortcuts_params(
    session_obj: &ObjectPath,
    specs: &[(&str, &str, &str)],
    parent_window: &str,
    handle_token: &str,
) -> glib::Variant {
    let shortcuts: Vec<(String, glib::VariantDict)> = specs
        .iter()
        .map(|(id, desc, trigger)| {
            let d = glib::VariantDict::new(None);
            d.insert("description", *desc);
            if !trigger.is_empty() {
                d.insert("preferred_trigger", *trigger);
            }
            ((*id).to_owned(), d)
        })
        .collect();
    let opts = glib::VariantDict::new(None);
    opts.insert("handle_token", handle_token);
    (session_obj, shortcuts, parent_window, &opts).to_variant()
}

// =============================================================================
// Typed D-Bus signal & reply decoders (never unbox `a{sv}` as `v`)
// =============================================================================

fn decode_response(params: &glib::Variant) -> Option<(u32, glib::VariantDict)> {
    params.get::<(u32, glib::VariantDict)>()
}

fn decode_owner_changed(params: &glib::Variant) -> Option<(ObjectPath, glib::VariantDict)> {
    params.get::<(ObjectPath, glib::VariantDict)>()
}

fn decode_shortcut_event(params: &glib::Variant) -> Option<(ObjectPath, String)> {
    let (path, id, _ts, _opts) = params.get::<(ObjectPath, String, u64, glib::VariantDict)>()?;
    Some((path, id))
}

fn decode_shortcuts_changed(params: &glib::Variant) -> Option<(ObjectPath, Vec<BoundShortcut>)> {
    if params.n_children() < 2 {
        return None;
    }
    let path: ObjectPath = params.try_child_get(0).ok()??;
    let list_var = params.child_value(1);
    Some((path, parse_shortcuts(&list_var)))
}

fn decode_fd_handle(reply: &glib::Variant) -> Option<i32> {
    let (Handle(idx),) = reply.get::<(Handle,)>()?;
    Some(idx)
}

/// Loads the saved single-use `restore_token`, if present and valid.
fn load_restore_token() -> Option<String> {
    let path = paths::portal_token().ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    sanitize_token(&text)
}

/// Atomically persists the rolling single-use `restore_token` (`0600`).
fn save_restore_token(token: &str) {
    let Some(clean) = sanitize_token(token) else {
        return;
    };
    if let Err(e) = paths::portal_token().and_then(|path| save::replace(&path, clean.as_bytes())) {
        eprintln!("yawp: could not save portal restore token: {e}");
    }
}

fn clear_restore_token() {
    if let Ok(path) = paths::portal_token() {
        let _ = std::fs::remove_file(path);
    }
}

fn sanitize_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn close_portal_request(conn: &gio::DBusConnection, req_path: &str) {
    let _ = conn.call_sync(
        Some(PORTAL_BUS),
        req_path,
        REQUEST_IFACE,
        "Close",
        None,
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
}

/// Reads a portal `Request::Response` signal asynchronously on `ctx`, returning
/// `(response_code, results_dict)` or closing the request cleanly on timeout.
fn await_portal_response(
    conn: &gio::DBusConnection,
    ctx: &glib::MainContext,
    req_path: &str,
    invoke: impl FnOnce() -> Result<glib::Variant, glib::Error>,
    timeout: Duration,
) -> io::Result<(u32, glib::VariantDict)> {
    let main_loop = glib::MainLoop::new(Some(ctx), false);
    let result_slot: Rc<RefCell<Option<(u32, glib::VariantDict)>>> = Rc::new(RefCell::new(None));
    let result_cb = Rc::clone(&result_slot);
    let loop_cb = main_loop.clone();
    let _sub = conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(REQUEST_IFACE),
        Some("Response"),
        Some(req_path),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            if let Some(decoded) = decode_response(sig.parameters) {
                *result_cb.borrow_mut() = Some(decoded);
                loop_cb.quit();
            }
        },
    );
    invoke().map_err(|e| io::Error::other(format!("portal call failed: {e}")))?;

    let loop_for_timeout = main_loop.clone();
    let timed_out = Arc::new(AtomicBool::new(false));
    let timed_out_flag = Arc::clone(&timed_out);
    let timeout_source =
        glib::timeout_source_new(timeout, None, glib::Priority::DEFAULT, move || {
            timed_out_flag.store(true, Ordering::Release);
            loop_for_timeout.quit();
            glib::ControlFlow::Break
        });
    timeout_source.attach(Some(ctx));

    main_loop.run();
    timeout_source.destroy();

    if let Some(pair) = result_slot.borrow_mut().take() {
        return Ok(pair);
    }
    if timed_out.load(Ordering::Acquire) {
        close_portal_request(conn, req_path);
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "desktop portal permission dialog timed out",
        ));
    }
    Err(io::Error::other("desktop portal closed without responding"))
}

// =============================================================================
// Subsystem A: RemoteDesktop + Clipboard portal (GNOME & KDE Wayland auto-paste)
// =============================================================================

static REMOTE_AVAILABLE: OnceLock<bool> = OnceLock::new();
static REMOTE_DECLINED: AtomicBool = AtomicBool::new(false);
static REMOTE_AUTHORIZED: AtomicBool = AtomicBool::new(false);
static REMOTE_ACTOR: OnceLock<Result<RemoteActorHandle, String>> = OnceLock::new();

/// Current authorization state for Preferences UI status text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemotePasteStatus {
    Ready,
    Declined,
    NeedsPermission,
}

pub fn remote_paste_status() -> RemotePasteStatus {
    if REMOTE_AUTHORIZED.load(Ordering::Acquire) {
        RemotePasteStatus::Ready
    } else if REMOTE_DECLINED.load(Ordering::Acquire) {
        RemotePasteStatus::Declined
    } else if load_restore_token().is_some() {
        RemotePasteStatus::Ready
    } else {
        RemotePasteStatus::NeedsPermission
    }
}

/// Whether the desktop offers `org.freedesktop.portal.RemoteDesktop` with keyboard support.
pub fn remote_desktop_available() -> bool {
    *REMOTE_AVAILABLE.get_or_init(|| {
        let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return false;
        };
        register_host_app(&conn);
        dbus_u32_property(&conn, REMOTE_DESKTOP_IFACE, "AvailableDeviceTypes")
            .is_some_and(|types| types & DEVICE_KEYBOARD != 0)
    })
}

/// Explicitly requests (or re-requests) automatic-pasting permission from the desktop.
pub fn authorize_remote_paste() -> io::Result<()> {
    REMOTE_DECLINED.store(false, Ordering::Release);
    remote_actor()?.request(RemoteCommand::Authorize)
}

/// Pastes `text` using the `RemoteDesktop` portal. When `use_portal_clipboard` is
/// true, the portal's own `Clipboard` interface sets and restores the clipboard
/// with zero focus stealing. Returns `Unsupported` (without sending `Shift+Insert`)
/// if `use_portal_clipboard` is requested on a portal without clipboard support.
pub fn paste_via_portal(text: &str, use_portal_clipboard: bool) -> io::Result<()> {
    if REMOTE_DECLINED.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "automatic pasting was not allowed; enable it in Preferences",
        ));
    }
    remote_actor()?.request(RemoteCommand::Paste {
        text: text.to_owned(),
        use_portal_clipboard,
    })
}

/// Presses `Shift+Insert` via the `RemoteDesktop` portal without touching the clipboard.
pub fn press_shift_insert() -> io::Result<()> {
    if REMOTE_DECLINED.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "automatic pasting was not allowed; enable it in Preferences",
        ));
    }
    remote_actor()?.request(RemoteCommand::PressShiftInsert)
}

/// Copies `text` to the clipboard through the `Clipboard` portal ONLY if a
/// session with clipboard support is already open (never blocks on a permission dialog).
pub fn copy_via_portal_if_open(text: &str) -> io::Result<()> {
    let Some(Ok(actor)) = REMOTE_ACTOR.get() else {
        return Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "no active portal session",
        ));
    };
    actor.request(RemoteCommand::CopyIfOpen(text.to_owned()))
}

enum RemoteCommand {
    Authorize,
    PressShiftInsert,
    Paste {
        text: String,
        use_portal_clipboard: bool,
    },
    CopyIfOpen(String),
}

struct RemoteMessage {
    command: RemoteCommand,
    reply: mpsc::Sender<io::Result<()>>,
}

struct RemoteActorHandle {
    tx: async_channel::Sender<RemoteMessage>,
    ctx: glib::MainContext,
}

impl RemoteActorHandle {
    fn request(&self, command: RemoteCommand) -> io::Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send_blocking(RemoteMessage {
                command,
                reply: reply_tx,
            })
            .map_err(|_| io::Error::other("portal worker is not running"))?;
        self.ctx.wakeup();
        reply_rx
            .recv()
            .map_err(|_| io::Error::other("portal worker stopped unexpectedly"))?
    }
}

fn remote_actor() -> io::Result<&'static RemoteActorHandle> {
    let handle = REMOTE_ACTOR.get_or_init(|| spawn_remote_actor().map_err(|e| e.to_string()));
    handle.as_ref().map_err(|e| io::Error::other(e.clone()))
}

#[derive(Clone)]
struct OfferedPayload {
    mime: String,
    bytes: Vec<u8>,
}

struct RemoteSession {
    handle: String,
    clipboard_enabled: bool,
    _closed_sub: gio::SignalSubscription,
    _owner_sub: Option<gio::SignalSubscription>,
    _transfer_sub: Option<gio::SignalSubscription>,
}

struct RemoteWorkerState {
    conn: gio::DBusConnection,
    ctx: glib::MainContext,
    session: Option<RemoteSession>,
    /// Whether we have observed at least one `SelectionOwnerChanged` signal.
    seen_owner_change: Arc<AtomicBool>,
    /// Offered MIME types currently on the desktop clipboard.
    current_mimes: Arc<Mutex<Vec<String>>>,
    /// Whether this session currently owns the desktop clipboard.
    we_own_clipboard: Arc<AtomicBool>,
    /// Payload currently offered by yawp to `SelectionTransfer` requests.
    offered: Arc<Mutex<Option<OfferedPayload>>>,
    /// Saved user clipboard awaiting restoration after `CLIPBOARD_SETTLE`.
    pending_restore: Arc<Mutex<Option<SavedPortalClipboard>>>,
    restore_generation: Arc<AtomicU64>,
}

#[derive(Clone)]
enum SavedPortalClipboard {
    Empty,
    Saved(OfferedPayload),
    Unknown,
}

struct BusyGuard<'a>(&'a Cell<bool>);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

fn spawn_remote_actor() -> io::Result<RemoteActorHandle> {
    let (tx, rx) = async_channel::unbounded::<RemoteMessage>();
    let (ready_tx, ready_rx) = mpsc::channel::<io::Result<glib::MainContext>>();
    thread::Builder::new()
        .name("portal-remote".into())
        .spawn(move || {
            let ctx = glib::MainContext::new();
            let _guard = match ctx.acquire() {
                Ok(guard) => guard,
                Err(e) => {
                    let _ = ready_tx.send(Err(io::Error::other(format!(
                        "could not acquire portal context: {e}"
                    ))));
                    return;
                }
            };
            let _ = ctx.with_thread_default(|| {
                let conn = match gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
                    Ok(conn) => conn,
                    Err(e) => {
                        let _ = ready_tx.send(Err(io::Error::other(format!(
                            "cannot connect to session D-Bus: {e}"
                        ))));
                        return;
                    }
                };
                register_host_app(&conn);
                let _ = ready_tx.send(Ok(ctx.clone()));

                let state = Rc::new(RefCell::new(RemoteWorkerState {
                    conn,
                    ctx: ctx.clone(),
                    session: None,
                    seen_owner_change: Arc::new(AtomicBool::new(false)),
                    current_mimes: Arc::new(Mutex::new(Vec::new())),
                    we_own_clipboard: Arc::new(AtomicBool::new(false)),
                    offered: Arc::new(Mutex::new(None)),
                    pending_restore: Arc::new(Mutex::new(None)),
                    restore_generation: Arc::new(AtomicU64::new(0)),
                }));

                // Event-driven receive on the portal MainContext: zero idle CPU wakeups,
                // zero polling latency, and strictly serialized command execution even
                // when handle_remote_command spins a nested MainLoop for Start().
                let main_loop = glib::MainLoop::new(Some(&ctx), false);
                let loop_quit = main_loop.clone();
                ctx.spawn_local(async move {
                    while let Ok(msg) = rx.recv().await {
                        let res = handle_remote_command(&state, msg.command);
                        let _ = msg.reply.send(res);
                    }
                    loop_quit.quit();
                });
                main_loop.run();
            });
        })?;
    let ctx = ready_rx
        .recv()
        .map_err(|_| io::Error::other("portal thread exited before starting"))??;
    Ok(RemoteActorHandle { tx, ctx })
}

fn invalidate_session(state: &Rc<RefCell<RemoteWorkerState>>) {
    let mut st = state.borrow_mut();
    if let Some(session) = st.session.take() {
        close_portal_session(&st.conn, &session.handle);
    }
    st.seen_owner_change.store(false, Ordering::Release);
    st.we_own_clipboard.store(false, Ordering::Release);
    REMOTE_AUTHORIZED.store(false, Ordering::Release);
}

fn handle_remote_command(
    state: &Rc<RefCell<RemoteWorkerState>>,
    command: RemoteCommand,
) -> io::Result<()> {
    match command {
        RemoteCommand::Authorize => ensure_remote_session(state).map(|_| ()),
        RemoteCommand::PressShiftInsert => {
            let (conn, handle) = ensure_remote_session(state)?;
            let res = send_shift_insert(&conn, &handle);
            if res.is_err() {
                invalidate_session(state);
            }
            res
        }
        RemoteCommand::CopyIfOpen(text) => {
            let st = state.borrow();
            // Always cancel any pending restore so copied text is never overwritten.
            st.restore_generation.fetch_add(1, Ordering::AcqRel);
            *st.pending_restore
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            let Some(session) = &st.session else {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "no active portal session",
                ));
            };
            if !session.clipboard_enabled {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "portal clipboard is not available",
                ));
            }
            let conn = st.conn.clone();
            let handle = session.handle.clone();
            let offered = Arc::clone(&st.offered);
            drop(st);
            let res = set_portal_clipboard(
                &conn,
                &handle,
                &offered,
                OfferedPayload {
                    mime: "text/plain;charset=utf-8".into(),
                    bytes: text.into_bytes(),
                },
            );
            if res.is_err() {
                invalidate_session(state);
            }
            res
        }
        RemoteCommand::Paste {
            text,
            use_portal_clipboard,
        } => {
            let (conn, handle) = ensure_remote_session(state)?;
            let clipboard_enabled = state
                .borrow()
                .session
                .as_ref()
                .is_some_and(|s| s.clipboard_enabled);
            if use_portal_clipboard {
                if !clipboard_enabled {
                    // Never send Shift+Insert without putting `text` on the clipboard:
                    // that would paste stale clipboard contents and drop the dictation.
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "desktop portal does not support clipboard access",
                    ));
                }
                paste_with_portal_clipboard(state, &conn, &handle, &text)
            } else {
                let res = send_shift_insert(&conn, &handle);
                if res.is_err() {
                    invalidate_session(state);
                }
                res
            }
        }
    }
}

fn paste_with_portal_clipboard(
    state: &Rc<RefCell<RemoteWorkerState>>,
    conn: &gio::DBusConnection,
    handle: &str,
    text: &str,
) -> io::Result<()> {
    // Allow any initial SelectionOwnerChanged signal to be delivered before snapshotting.
    let ctx = state.borrow().ctx.clone();
    if !state.borrow().seen_owner_change.load(Ordering::Acquire) {
        pump_context(&ctx, Duration::from_millis(20));
    }

    let (generation, saved, offered, pending_restore, gen_cell) = {
        let st = state.borrow();
        let next_gen = st.restore_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let reused = st
            .pending_restore
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let saved = reused.unwrap_or_else(|| save_portal_clipboard(conn, handle, &st));
        (
            next_gen,
            saved,
            Arc::clone(&st.offered),
            Arc::clone(&st.pending_restore),
            Arc::clone(&st.restore_generation),
        )
    };

    if let Err(e) = set_portal_clipboard(
        conn,
        handle,
        &offered,
        OfferedPayload {
            mime: "text/plain;charset=utf-8".into(),
            bytes: text.as_bytes().to_vec(),
        },
    ) {
        invalidate_session(state);
        return Err(e);
    }

    // Let the compositor register the new selection owner before Shift+Insert arrives.
    pump_context(&ctx, Duration::from_millis(20));

    if let Err(e) = send_shift_insert(conn, handle) {
        invalidate_session(state);
        return Err(e);
    }

    *pending_restore
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(saved);
    let conn_restore = conn.clone();
    let handle_restore = handle.to_owned();
    let offered_restore = offered;
    let pending_restore_cb = pending_restore;
    let source =
        glib::timeout_source_new(CLIPBOARD_SETTLE, None, glib::Priority::DEFAULT, move || {
            if gen_cell.load(Ordering::Acquire) == generation
                && let Some(saved) = pending_restore_cb
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
            {
                restore_portal_clipboard(&conn_restore, &handle_restore, &offered_restore, saved);
            }
            glib::ControlFlow::Break
        });
    source.attach(Some(&ctx));
    Ok(())
}

fn pump_context(ctx: &glib::MainContext, duration: Duration) {
    let main_loop = glib::MainLoop::new(Some(ctx), false);
    let quit = main_loop.clone();
    let source = glib::timeout_source_new(duration, None, glib::Priority::DEFAULT, move || {
        quit.quit();
        glib::ControlFlow::Break
    });
    source.attach(Some(ctx));
    main_loop.run();
    source.destroy();
}

fn create_remote_session_handle(
    conn: &gio::DBusConnection,
    ctx: &glib::MainContext,
    unique: &str,
) -> io::Result<String> {
    let create_token = next_token("rd_create");
    let session_token = next_token("rd_sess");
    let req_create = request_path(unique, &create_token);
    let (code, results) = await_portal_response(
        conn,
        ctx,
        &req_create,
        || {
            let params = build_create_session_params(&create_token, &session_token);
            conn.call_sync(
                Some(PORTAL_BUS),
                PORTAL_PATH,
                REMOTE_DESKTOP_IFACE,
                "CreateSession",
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                CALL_TIMEOUT_MS,
                gio::Cancellable::NONE,
            )
        },
        SILENT_WAIT,
    )?;
    if code != 0 {
        return Err(io::Error::other(format!(
            "RemoteDesktop CreateSession failed (code {code})"
        )));
    }
    results
        .lookup::<String>("session_handle")
        .ok()
        .flatten()
        .ok_or_else(|| io::Error::other("RemoteDesktop session had no handle"))
}

fn select_remote_devices(
    conn: &gio::DBusConnection,
    ctx: &glib::MainContext,
    unique: &str,
    session_obj: &ObjectPath,
) -> io::Result<bool> {
    let saved_token = load_restore_token();
    let select_token = next_token("rd_select");
    let req_select = request_path(unique, &select_token);
    let (code, _) = await_portal_response(
        conn,
        ctx,
        &req_select,
        || {
            let params =
                build_select_devices_params(session_obj, &select_token, saved_token.as_deref());
            conn.call_sync(
                Some(PORTAL_BUS),
                PORTAL_PATH,
                REMOTE_DESKTOP_IFACE,
                "SelectDevices",
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                CALL_TIMEOUT_MS,
                gio::Cancellable::NONE,
            )
        },
        SILENT_WAIT,
    )?;
    if code != 0 {
        return Err(io::Error::other(format!(
            "RemoteDesktop SelectDevices failed (code {code})"
        )));
    }
    // Optional: succeeds on GNOME 45+ and KDE Plasma 6.
    let clip_params = build_request_clipboard_params(session_obj);
    Ok(conn
        .call_sync(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            CLIPBOARD_IFACE,
            "RequestClipboard",
            Some(&clip_params),
            None,
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .is_ok())
}

fn start_remote_desktop_session(
    conn: &gio::DBusConnection,
    ctx: &glib::MainContext,
    unique: &str,
    session_obj: &ObjectPath,
    clipboard_requested: bool,
) -> io::Result<bool> {
    let start_token = next_token("rd_start");
    let req_start = request_path(unique, &start_token);
    let (code, start_results) = await_portal_response(
        conn,
        ctx,
        &req_start,
        || {
            let params = build_start_params(session_obj, "", &start_token);
            conn.call_sync(
                Some(PORTAL_BUS),
                PORTAL_PATH,
                REMOTE_DESKTOP_IFACE,
                "Start",
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                CALL_TIMEOUT_MS,
                gio::Cancellable::NONE,
            )
        },
        INTERACTIVE_WAIT,
    )?;
    if code != 0 {
        clear_restore_token();
        REMOTE_DECLINED.store(true, Ordering::Release);
        REMOTE_AUTHORIZED.store(false, Ordering::Release);
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "automatic pasting was cancelled; enable it in Preferences",
        ));
    }

    let authorized_devices = start_results
        .lookup::<u32>("devices")
        .ok()
        .flatten()
        .unwrap_or(0);
    if !authorized_has_keyboard(authorized_devices) {
        clear_restore_token();
        REMOTE_DECLINED.store(true, Ordering::Release);
        REMOTE_AUTHORIZED.store(false, Ordering::Release);
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "keyboard permission was not enabled; allow Keyboard access in Preferences",
        ));
    }

    if let Ok(Some(new_token)) = start_results.lookup::<String>("restore_token") {
        save_restore_token(&new_token);
    }
    REMOTE_DECLINED.store(false, Ordering::Release);
    REMOTE_AUTHORIZED.store(true, Ordering::Release);
    Ok(clipboard_requested
        && start_results
            .lookup::<bool>("clipboard_enabled")
            .ok()
            .flatten()
            .unwrap_or(false))
}

fn authorized_has_keyboard(devices: u32) -> bool {
    devices & DEVICE_KEYBOARD != 0
}

fn subscribe_portal_clipboard(
    conn: &gio::DBusConnection,
    session_handle: &str,
    seen_owner_change: &Arc<AtomicBool>,
    current_mimes: &Arc<Mutex<Vec<String>>>,
    we_own: &Arc<AtomicBool>,
    offered: &Arc<Mutex<Option<OfferedPayload>>>,
) -> (gio::SignalSubscription, gio::SignalSubscription) {
    let seen_cb = Arc::clone(seen_owner_change);
    let mimes_cb = Arc::clone(current_mimes);
    let we_own_cb = Arc::clone(we_own);
    let session_for_owner = session_handle.to_owned();
    let owner = conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(CLIPBOARD_IFACE),
        Some("SelectionOwnerChanged"),
        Some(PORTAL_PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            let Some((path, dict)) = decode_owner_changed(sig.parameters) else {
                return;
            };
            if path.as_str() != session_for_owner {
                return;
            }
            let is_ours = dict
                .lookup::<bool>("session_is_owner")
                .ok()
                .flatten()
                .unwrap_or(false);
            we_own_cb.store(is_ours, Ordering::Release);
            let mimes = parse_mime_types(&dict);
            *mimes_cb
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = mimes;
            seen_cb.store(true, Ordering::Release);
        },
    );

    let conn_transfer = conn.clone();
    let offered_cb = Arc::clone(offered);
    let session_for_transfer = session_handle.to_owned();
    let transfer = conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(CLIPBOARD_IFACE),
        Some("SelectionTransfer"),
        Some(PORTAL_PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            let Some((path, mime, serial)) = sig.parameters.get::<(ObjectPath, String, u32)>()
            else {
                return;
            };
            if path.as_str() != session_for_transfer {
                return;
            }
            let payload = offered_cb
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            serve_selection_transfer(
                &conn_transfer,
                &session_for_transfer,
                &mime,
                serial,
                payload,
            );
        },
    );
    (owner, transfer)
}

fn ensure_remote_session(
    state: &Rc<RefCell<RemoteWorkerState>>,
) -> io::Result<(gio::DBusConnection, String)> {
    {
        let st = state.borrow();
        if let Some(session) = &st.session {
            return Ok((st.conn.clone(), session.handle.clone()));
        }
    }

    let (conn, ctx, seen_owner, current_mimes, we_own, offered) = {
        let st = state.borrow();
        st.seen_owner_change.store(false, Ordering::Release);
        st.we_own_clipboard.store(false, Ordering::Release);
        (
            st.conn.clone(),
            st.ctx.clone(),
            Arc::clone(&st.seen_owner_change),
            Arc::clone(&st.current_mimes),
            Arc::clone(&st.we_own_clipboard),
            Arc::clone(&st.offered),
        )
    };

    let unique = conn
        .unique_name()
        .ok_or_else(|| io::Error::other("session D-Bus has no unique name"))?;
    let session_handle = create_remote_session_handle(&conn, &ctx, unique.as_str())?;
    let session_obj = match ObjectPath::try_from(session_handle.as_str()) {
        Ok(obj) => obj,
        Err(e) => {
            close_portal_session(&conn, &session_handle);
            return Err(io::Error::other(format!("invalid session path: {e}")));
        }
    };

    let clipboard_requested =
        match select_remote_devices(&conn, &ctx, unique.as_str(), &session_obj) {
            Ok(requested) => requested,
            Err(e) => {
                close_portal_session(&conn, &session_handle);
                return Err(e);
            }
        };

    // Subscribe to SelectionOwnerChanged & SelectionTransfer BEFORE Start() so the
    // initial owner notification emitted upon Start() is never missed.
    let (owner_sub, transfer_sub) = if clipboard_requested {
        let (owner, transfer) = subscribe_portal_clipboard(
            &conn,
            &session_handle,
            &seen_owner,
            &current_mimes,
            &we_own,
            &offered,
        );
        (Some(owner), Some(transfer))
    } else {
        (None, None)
    };

    let clipboard_enabled = match start_remote_desktop_session(
        &conn,
        &ctx,
        unique.as_str(),
        &session_obj,
        clipboard_requested,
    ) {
        Ok(enabled) => enabled,
        Err(e) => {
            close_portal_session(&conn, &session_handle);
            return Err(e);
        }
    };

    let state_weak = Rc::downgrade(state);
    let closed_sub = conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(SESSION_IFACE),
        Some("Closed"),
        Some(&session_handle),
        None,
        gio::DBusSignalFlags::NONE,
        move |_| {
            if let Some(state) = state_weak.upgrade() {
                let mut st = state.borrow_mut();
                st.session = None;
                st.seen_owner_change.store(false, Ordering::Release);
                st.we_own_clipboard.store(false, Ordering::Release);
                REMOTE_AUTHORIZED.store(false, Ordering::Release);
            }
        },
    );

    let (owner_sub, transfer_sub) = if clipboard_enabled {
        (owner_sub, transfer_sub)
    } else {
        (None, None)
    };

    state.borrow_mut().session = Some(RemoteSession {
        handle: session_handle.clone(),
        clipboard_enabled,
        _closed_sub: closed_sub,
        _owner_sub: owner_sub,
        _transfer_sub: transfer_sub,
    });
    Ok((conn, session_handle))
}

fn parse_mime_types(dict: &glib::VariantDict) -> Vec<String> {
    // Portal spec stores `mime_types` as `(as)` (or `as` in some implementations).
    if let Ok(Some((list,))) = dict.lookup::<(Vec<String>,)>("mime_types") {
        return list;
    }
    if let Ok(Some(list)) = dict.lookup::<Vec<String>>("mime_types") {
        return list;
    }
    Vec::new()
}

/// Writes `bytes` to a potentially `O_NONBLOCK` pipe FD with a bounded deadline.
fn write_all_bounded(file: &mut File, bytes: &[u8], timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut offset = 0;
    while offset < bytes.len() {
        match file.write(&bytes[offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "clipboard pipe closed early",
                ));
            }
            Ok(n) => offset += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "clipboard write timed out",
                    ));
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Reads up to `limit` bytes from a potentially `O_NONBLOCK` pipe FD with a bounded deadline.
fn read_all_bounded(file: &mut File, limit: u64, timeout: Duration) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if (out.len() + n) as u64 > limit {
                    return Err(io::Error::other("clipboard payload too large"));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "clipboard read timed out",
                    ));
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
}

fn mime_matches(requested: &str, offered: &str) -> bool {
    requested == offered || (offered == "text/plain;charset=utf-8" && requested == "text/plain")
}

fn serve_selection_transfer(
    conn: &gio::DBusConnection,
    session_handle: &str,
    requested_mime: &str,
    serial: u32,
    payload: Option<OfferedPayload>,
) {
    let Some(payload) = payload.filter(|p| mime_matches(requested_mime, &p.mime)) else {
        send_write_done(conn, session_handle, serial, false);
        return;
    };
    let Ok(session_obj) = ObjectPath::try_from(session_handle) else {
        return;
    };
    let params = build_selection_write_params(&session_obj, serial);
    let reply = conn.call_with_unix_fd_list_sync(
        Some(PORTAL_BUS),
        PORTAL_PATH,
        CLIPBOARD_IFACE,
        "SelectionWrite",
        Some(&params),
        Some(glib::VariantTy::new("(h)").unwrap_or(glib::VariantTy::ANY)),
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::UnixFDList::NONE,
        gio::Cancellable::NONE,
    );
    let Ok((val, Some(fd_list))) = reply else {
        send_write_done(conn, session_handle, serial, false);
        return;
    };
    let Some(fd_idx) = decode_fd_handle(&val) else {
        send_write_done(conn, session_handle, serial, false);
        return;
    };
    let Ok(owned_fd) = fd_list.get(fd_idx) else {
        send_write_done(conn, session_handle, serial, false);
        return;
    };
    let conn_done = conn.clone();
    let handle_done = session_handle.to_owned();
    let _ = thread::Builder::new()
        .name("portal-clip-wr".into())
        .spawn(move || {
            let mut file = File::from(owned_fd);
            let ok = write_all_bounded(&mut file, &payload.bytes, FD_IO_TIMEOUT).is_ok();
            drop(file);
            send_write_done(&conn_done, &handle_done, serial, ok);
        });
}

fn send_write_done(conn: &gio::DBusConnection, session_handle: &str, serial: u32, success: bool) {
    let Ok(session_obj) = ObjectPath::try_from(session_handle) else {
        return;
    };
    let params = build_selection_write_done_params(&session_obj, serial, success);
    let _ = conn.call_sync(
        Some(PORTAL_BUS),
        PORTAL_PATH,
        CLIPBOARD_IFACE,
        "SelectionWriteDone",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
}

fn save_portal_clipboard(
    conn: &gio::DBusConnection,
    session_handle: &str,
    state: &RemoteWorkerState,
) -> SavedPortalClipboard {
    if state.we_own_clipboard.load(Ordering::Acquire) {
        // Yawp currently owns the clipboard (e.g. from restoring the user's prior
        // clipboard after a previous dictation); snapshot our own offered payload.
        let offered = state
            .offered
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        return offered.map_or(SavedPortalClipboard::Empty, SavedPortalClipboard::Saved);
    }
    if !state.seen_owner_change.load(Ordering::Acquire) {
        // Never clear a clipboard we have not yet observed.
        return SavedPortalClipboard::Unknown;
    }
    let mimes = state
        .current_mimes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if mimes.is_empty() {
        return SavedPortalClipboard::Empty;
    }
    let joined = mimes.join("\n");
    let Some(mime) = typing::preferred_mime(&joined).map(str::to_owned) else {
        // Nothing worth keeping, or a password: clear after pasting rather than restore.
        return SavedPortalClipboard::Empty;
    };
    let Ok(session_obj) = ObjectPath::try_from(session_handle) else {
        return SavedPortalClipboard::Unknown;
    };
    let params = build_selection_read_params(&session_obj, &mime);
    let reply = conn.call_with_unix_fd_list_sync(
        Some(PORTAL_BUS),
        PORTAL_PATH,
        CLIPBOARD_IFACE,
        "SelectionRead",
        Some(&params),
        Some(glib::VariantTy::new("(h)").unwrap_or(glib::VariantTy::ANY)),
        gio::DBusCallFlags::NONE,
        1_000,
        gio::UnixFDList::NONE,
        gio::Cancellable::NONE,
    );
    let Ok((val, Some(fd_list))) = reply else {
        return SavedPortalClipboard::Unknown;
    };
    let Some(fd_idx) = decode_fd_handle(&val) else {
        return SavedPortalClipboard::Unknown;
    };
    let Ok(owned_fd) = fd_list.get(fd_idx) else {
        return SavedPortalClipboard::Unknown;
    };
    let (tx, rx) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("portal-clip-rd".into())
        .spawn(move || {
            let mut file = File::from(owned_fd);
            let res = read_all_bounded(&mut file, CLIPBOARD_READ_LIMIT, FD_IO_TIMEOUT);
            let _ = tx.send(res);
        });
    match rx.recv_timeout(Duration::from_secs(1)) {
        Ok(Ok(bytes)) => SavedPortalClipboard::Saved(OfferedPayload { mime, bytes }),
        _ => SavedPortalClipboard::Unknown,
    }
}

fn set_portal_clipboard(
    conn: &gio::DBusConnection,
    session_handle: &str,
    offered: &Arc<Mutex<Option<OfferedPayload>>>,
    payload: OfferedPayload,
) -> io::Result<()> {
    let mimes: Vec<String> = if payload.mime == "text/plain;charset=utf-8" {
        vec!["text/plain;charset=utf-8".into(), "text/plain".into()]
    } else {
        vec![payload.mime.clone()]
    };
    *offered
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(payload);
    let session_obj = ObjectPath::try_from(session_handle)
        .map_err(|e| io::Error::other(format!("invalid session path: {e}")))?;
    let params = build_set_selection_params(&session_obj, &mimes);
    conn.call_sync(
        Some(PORTAL_BUS),
        PORTAL_PATH,
        CLIPBOARD_IFACE,
        "SetSelection",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .map_err(|e| io::Error::other(format!("portal SetSelection failed: {e}")))?;
    Ok(())
}

fn restore_portal_clipboard(
    conn: &gio::DBusConnection,
    session_handle: &str,
    offered: &Arc<Mutex<Option<OfferedPayload>>>,
    saved: SavedPortalClipboard,
) {
    match saved {
        SavedPortalClipboard::Saved(payload) => {
            if let Err(e) = set_portal_clipboard(conn, session_handle, offered, payload) {
                eprintln!("yawp: could not restore portal clipboard: {e}");
            }
        }
        SavedPortalClipboard::Empty => {
            *offered
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            if let Ok(session_obj) = ObjectPath::try_from(session_handle) {
                let params = build_set_selection_params(&session_obj, &[]);
                let _ = conn.call_sync(
                    Some(PORTAL_BUS),
                    PORTAL_PATH,
                    CLIPBOARD_IFACE,
                    "SetSelection",
                    Some(&params),
                    None,
                    gio::DBusCallFlags::NONE,
                    CALL_TIMEOUT_MS,
                    gio::Cancellable::NONE,
                );
            }
        }
        SavedPortalClipboard::Unknown => {}
    }
}

fn send_shift_insert(conn: &gio::DBusConnection, session_handle: &str) -> io::Result<()> {
    let session_obj = ObjectPath::try_from(session_handle)
        .map_err(|e| io::Error::other(format!("invalid session path: {e}")))?;
    for (keysym, pressed) in [
        (XK_SHIFT_L, 1u32),
        (XK_INSERT, 1u32),
        (XK_INSERT, 0u32),
        (XK_SHIFT_L, 0u32),
    ] {
        let params = build_notify_keysym_params(&session_obj, keysym, pressed);
        conn.call_sync(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            REMOTE_DESKTOP_IFACE,
            "NotifyKeyboardKeysym",
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .map_err(|e| io::Error::other(format!("portal key press failed: {e}")))?;
    }
    Ok(())
}

fn close_portal_session(conn: &gio::DBusConnection, session_handle: &str) {
    let _ = conn.call_sync(
        Some(PORTAL_BUS),
        session_handle,
        SESSION_IFACE,
        "Close",
        None,
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
    );
}

// =============================================================================
// Subsystem B: GlobalShortcuts portal (Hold-to-talk + Press-to-toggle)
// =============================================================================

/// A shortcut currently bound through `org.freedesktop.portal.GlobalShortcuts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundShortcut {
    pub id: String,
    pub description: String,
    pub trigger: String,
}

/// Maps a portal shortcut event (`shortcut_id`, `pressed`) to a yawp command.
/// Hold-to-talk fires `Start` on press and `Stop` on release; toggle/note/cancel
/// act only on press.
pub fn command_for_shortcut(shortcut_id: &str, pressed: bool) -> Option<Command> {
    match (shortcut_id, pressed) {
        (SHORTCUT_HOLD, true) => Some(Command::Start),
        (SHORTCUT_HOLD, false) => Some(Command::Stop),
        (SHORTCUT_TOGGLE, true) => Some(Command::Toggle),
        (SHORTCUT_NOTE, true) => Some(Command::Note),
        (SHORTCUT_CANCEL, true) => Some(Command::Cancel),
        _ => None,
    }
}

struct ShortcutsSession {
    handle: String,
    bound_called: bool,
    registered_all: bool,
    _activated: gio::SignalSubscription,
    _deactivated: gio::SignalSubscription,
    _changed: gio::SignalSubscription,
    pending_bind: Option<gio::SignalSubscription>,
}

/// Active `org.freedesktop.portal.GlobalShortcuts` manager living on the GTK main loop.
pub struct GlobalShortcuts {
    conn: gio::DBusConnection,
    version: u32,
    session: RefCell<ShortcutsSession>,
    configuring: Cell<bool>,
    bound: Rc<RefCell<Vec<BoundShortcut>>>,
    on_command: Rc<dyn Fn(Command)>,
    on_changed: Rc<dyn Fn(Vec<BoundShortcut>)>,
}

impl fmt::Debug for GlobalShortcuts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlobalShortcuts")
            .field("version", &self.version)
            .field("bound", &self.bound.borrow().len())
            .finish_non_exhaustive()
    }
}

fn create_shortcuts_session_handle(conn: &gio::DBusConnection, unique: &str) -> Option<String> {
    let ctx = glib::MainContext::default();
    let create_token = next_token("gs_create");
    let session_token = next_token("gs_sess");
    let req_path = request_path(unique, &create_token);
    let (code, results) = await_portal_response(
        conn,
        &ctx,
        &req_path,
        || {
            let params = build_create_session_params(&create_token, &session_token);
            conn.call_sync(
                Some(PORTAL_BUS),
                PORTAL_PATH,
                GLOBAL_SHORTCUTS_IFACE,
                "CreateSession",
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                CALL_TIMEOUT_MS,
                gio::Cancellable::NONE,
            )
        },
        SILENT_WAIT,
    )
    .ok()?;
    if code != 0 {
        return None;
    }
    results.lookup::<String>("session_handle").ok().flatten()
}

fn subscribe_shortcut_event(
    conn: &gio::DBusConnection,
    session_handle: &str,
    signal: &str,
    pressed: bool,
    on_command: Rc<dyn Fn(Command)>,
) -> gio::SignalSubscription {
    let handle = session_handle.to_owned();
    conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(GLOBAL_SHORTCUTS_IFACE),
        Some(signal),
        Some(PORTAL_PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            let Some((path, id)) = decode_shortcut_event(sig.parameters) else {
                return;
            };
            if path.as_str() == handle
                && let Some(cmd) = command_for_shortcut(&id, pressed)
            {
                on_command(cmd);
            }
        },
    )
}

fn open_shortcuts_session(
    conn: &gio::DBusConnection,
    bound: &Rc<RefCell<Vec<BoundShortcut>>>,
    on_command: &Rc<dyn Fn(Command)>,
    on_changed: &Rc<dyn Fn(Vec<BoundShortcut>)>,
) -> Option<ShortcutsSession> {
    let unique = conn.unique_name()?;
    let handle = create_shortcuts_session_handle(conn, unique.as_str())?;
    let activated =
        subscribe_shortcut_event(conn, &handle, "Activated", true, Rc::clone(on_command));
    let deactivated =
        subscribe_shortcut_event(conn, &handle, "Deactivated", false, Rc::clone(on_command));

    let bound_cb = Rc::clone(bound);
    let handle_changed = handle.clone();
    let on_changed_cb = Rc::clone(on_changed);
    let changed = conn.subscribe_to_signal(
        Some(PORTAL_BUS),
        Some(GLOBAL_SHORTCUTS_IFACE),
        Some("ShortcutsChanged"),
        Some(PORTAL_PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            let Some((path, parsed)) = decode_shortcuts_changed(sig.parameters) else {
                return;
            };
            if path.as_str() == handle_changed {
                bound_cb.borrow_mut().clone_from(&parsed);
                on_changed_cb(parsed);
            }
        },
    );
    Some(ShortcutsSession {
        handle,
        bound_called: false,
        registered_all: false,
        _activated: activated,
        _deactivated: deactivated,
        _changed: changed,
        pending_bind: None,
    })
}

impl GlobalShortcuts {
    /// Connects silently to `org.freedesktop.portal.GlobalShortcuts` without showing
    /// any dialog. Previously bound shortcuts are re-bound silently on the new session
    /// so they work immediately after restart.
    pub fn connect(
        on_command: impl Fn(Command) + 'static,
        on_changed: impl Fn(Vec<BoundShortcut>) + 'static,
    ) -> Option<Self> {
        let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        register_host_app(&conn);
        let version = dbus_u32_property(&conn, GLOBAL_SHORTCUTS_IFACE, "version")?;
        let bound = Rc::new(RefCell::new(Vec::new()));
        let on_cmd: Rc<dyn Fn(Command)> = Rc::new(on_command);
        let on_chg: Rc<dyn Fn(Vec<BoundShortcut>)> = Rc::new(on_changed);
        let session = open_shortcuts_session(&conn, &bound, &on_cmd, &on_chg)?;

        let me = Self {
            conn,
            version,
            session: RefCell::new(session),
            configuring: Cell::new(false),
            bound,
            on_command: on_cmd,
            on_changed: on_chg,
        };
        if let Ok(initial) = me.list_shortcuts()
            && !initial.is_empty()
        {
            me.bound.borrow_mut().clone_from(&initial);
            (me.on_changed)(initial.clone());
            // Per spec, shortcuts listed from a prior session must be re-bound on the
            // new session to become active; portals suppress UI when all IDs already exist.
            let known: Vec<(&str, &str, &str)> = SHORTCUT_SPECS
                .iter()
                .copied()
                .filter(|(id, _, _)| initial.iter().any(|s| s.id == *id))
                .collect();
            if !known.is_empty() {
                let _ = me.bind_shortcuts_async(&known, "");
            }
        }
        Some(me)
    }

    pub fn shortcuts(&self) -> Vec<BoundShortcut> {
        self.bound.borrow().clone()
    }

    fn list_shortcuts(&self) -> io::Result<Vec<BoundShortcut>> {
        let unique = self
            .conn
            .unique_name()
            .ok_or_else(|| io::Error::other("no D-Bus unique name"))?;
        let handle = self.session.borrow().handle.clone();
        let session_obj = ObjectPath::try_from(handle.as_str())
            .map_err(|e| io::Error::other(format!("invalid session path: {e}")))?;
        let token = next_token("gs_list");
        let req_path = request_path(unique.as_str(), &token);
        let (code, results) = await_portal_response(
            &self.conn,
            &glib::MainContext::default(),
            &req_path,
            || {
                let params = build_list_shortcuts_params(&session_obj, &token);
                self.conn.call_sync(
                    Some(PORTAL_BUS),
                    PORTAL_PATH,
                    GLOBAL_SHORTCUTS_IFACE,
                    "ListShortcuts",
                    Some(&params),
                    None,
                    gio::DBusCallFlags::NONE,
                    CALL_TIMEOUT_MS,
                    gio::Cancellable::NONE,
                )
            },
            SILENT_WAIT,
        )?;
        if code != 0 {
            return Ok(Vec::new());
        }
        Ok(results
            .lookup_value("shortcuts", None)
            .map_or_default(|v| parse_shortcuts(&v)))
    }

    /// Opens the desktop's native shortcut configuration dialog for yawp's
    /// hold-to-talk and tap-to-toggle shortcuts.
    pub fn configure(&self, parent_window: &str) -> io::Result<()> {
        if self.configuring.replace(true) {
            return Ok(());
        }
        let _guard = BusyGuard(&self.configuring);

        let (handle, bound_called, registered_all) = {
            let s = self.session.borrow();
            (s.handle.clone(), s.bound_called, s.registered_all)
        };
        let session_obj = ObjectPath::try_from(handle.as_str())
            .map_err(|e| io::Error::other(format!("invalid session path: {e}")))?;

        // Portal v2 `ConfigureShortcuts` only configures shortcuts already bound to
        // this session; only take it when all of SHORTCUT_SPECS are registered here.
        if self.version >= 2 && registered_all {
            let params = build_configure_shortcuts_params(&session_obj, parent_window);
            if self
                .conn
                .call_sync(
                    Some(PORTAL_BUS),
                    PORTAL_PATH,
                    GLOBAL_SHORTCUTS_IFACE,
                    "ConfigureShortcuts",
                    Some(&params),
                    None,
                    gio::DBusCallFlags::NONE,
                    CALL_TIMEOUT_MS,
                    gio::Cancellable::NONE,
                )
                .is_ok()
            {
                return Ok(());
            }
        }

        // Per GlobalShortcuts spec, BindShortcuts may only be called once per session;
        // recreate the session cleanly if BindShortcuts was already called on this one.
        if bound_called {
            let fresh =
                open_shortcuts_session(&self.conn, &self.bound, &self.on_command, &self.on_changed)
                    .ok_or_else(|| {
                        io::Error::other("could not recreate global shortcuts session")
                    })?;
            let old = self.session.replace(fresh);
            close_portal_session(&self.conn, &old.handle);
        }

        self.bind_shortcuts_async(&SHORTCUT_SPECS, parent_window)
    }

    fn bind_shortcuts_async(
        &self,
        specs: &[(&str, &str, &str)],
        parent_window: &str,
    ) -> io::Result<()> {
        let unique = self
            .conn
            .unique_name()
            .ok_or_else(|| io::Error::other("no D-Bus unique name"))?;
        let handle = self.session.borrow().handle.clone();
        let session_obj = ObjectPath::try_from(handle.as_str())
            .map_err(|e| io::Error::other(format!("invalid session path: {e}")))?;
        let token = next_token("gs_bind");
        let req_path = request_path(unique.as_str(), &token);
        let params = build_bind_shortcuts_params(&session_obj, specs, parent_window, &token);

        let bound_cb = Rc::clone(&self.bound);
        let on_changed_cb = Rc::clone(&self.on_changed);
        let sub = self.conn.subscribe_to_signal(
            Some(PORTAL_BUS),
            Some(REQUEST_IFACE),
            Some("Response"),
            Some(&req_path),
            None,
            gio::DBusSignalFlags::NONE,
            move |sig| {
                if let Some((0, dict)) = decode_response(sig.parameters)
                    && let Some(shortcuts_var) = dict.lookup_value("shortcuts", None)
                {
                    let parsed = parse_shortcuts(&shortcuts_var);
                    bound_cb.borrow_mut().clone_from(&parsed);
                    on_changed_cb(parsed);
                }
            },
        );
        self.session.borrow_mut().pending_bind = Some(sub);

        let res = self.conn.call_sync(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            GLOBAL_SHORTCUTS_IFACE,
            "BindShortcuts",
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            CALL_TIMEOUT_MS,
            gio::Cancellable::NONE,
        );
        if let Err(e) = res {
            self.session.borrow_mut().pending_bind = None;
            return Err(io::Error::other(format!(
                "portal BindShortcuts failed: {e}"
            )));
        }
        let mut s = self.session.borrow_mut();
        s.bound_called = true;
        s.registered_all = specs.len() == SHORTCUT_SPECS.len();
        Ok(())
    }
}

impl Drop for GlobalShortcuts {
    fn drop(&mut self) {
        close_portal_session(&self.conn, &self.session.borrow().handle);
    }
}

fn parse_shortcuts(variant: &glib::Variant) -> Vec<BoundShortcut> {
    let mut out = Vec::new();
    let count = variant.n_children();
    for i in 0..count {
        let child = variant.child_value(i);
        let Some((id, dict)) = child.get::<(String, glib::VariantDict)>() else {
            continue;
        };
        let description = dict
            .lookup::<String>("description")
            .ok()
            .flatten()
            .unwrap_or_default();
        let trigger = dict
            .lookup::<String>("trigger_description")
            .ok()
            .flatten()
            .unwrap_or_default();
        out.push(BoundShortcut {
            id,
            description,
            trigger,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use gtk::glib::{
        self,
        prelude::*,
        variant::{Handle, ObjectPath},
    };
    use yawp_ctl::Command;

    use super::{
        BoundShortcut, SHORTCUT_CANCEL, SHORTCUT_HOLD, SHORTCUT_NOTE, SHORTCUT_SPECS,
        SHORTCUT_TOGGLE, build_bind_shortcuts_params, build_configure_shortcuts_params,
        build_create_session_params, build_list_shortcuts_params, build_notify_keysym_params,
        build_registry_register_params, build_request_clipboard_params,
        build_select_devices_params, build_selection_read_params,
        build_selection_write_done_params, build_selection_write_params,
        build_set_selection_params, build_start_params, command_for_shortcut, decode_fd_handle,
        decode_owner_changed, decode_response, decode_shortcut_event, decode_shortcuts_changed,
        parse_mime_types, request_path, sanitize_token,
    };

    #[test]
    fn portal_request_path_escapes_unique_bus_name() {
        assert_eq!(
            request_path(":1.234", "yawp_rd_1"),
            "/org/freedesktop/portal/desktop/request/1_234/yawp_rd_1"
        );
    }

    #[test]
    fn restore_token_rejects_empty_and_control_chars() {
        assert_eq!(sanitize_token(""), None);
        assert_eq!(sanitize_token("   \n"), None);
        assert_eq!(sanitize_token("abc\x00def"), None);
        assert_eq!(
            sanitize_token("  550e8400-e29b-41d4-a716-446655440000\n"),
            Some("550e8400-e29b-41d4-a716-446655440000".into())
        );
    }

    #[test]
    fn global_shortcuts_support_both_hold_to_talk_and_tap_to_toggle() {
        assert_eq!(
            command_for_shortcut(SHORTCUT_HOLD, true),
            Some(Command::Start)
        );
        assert_eq!(
            command_for_shortcut(SHORTCUT_HOLD, false),
            Some(Command::Stop)
        );
        assert_eq!(
            command_for_shortcut(SHORTCUT_TOGGLE, true),
            Some(Command::Toggle)
        );
        assert_eq!(command_for_shortcut(SHORTCUT_TOGGLE, false), None);
        assert_eq!(
            command_for_shortcut(SHORTCUT_NOTE, true),
            Some(Command::Note)
        );
        assert_eq!(
            command_for_shortcut(SHORTCUT_CANCEL, true),
            Some(Command::Cancel)
        );
        assert_eq!(command_for_shortcut("unknown", true), None);
    }

    #[test]
    fn dbus_method_parameter_signatures_match_portal_xml_specs() -> Result<(), glib::BoolError> {
        let sess = ObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_1/s")?;
        assert_eq!(
            build_registry_register_params("io.github.bebhuvan.Yawp")
                .type_()
                .as_str(),
            "(sa{sv})"
        );
        assert_eq!(
            build_create_session_params("tok", "sess").type_().as_str(),
            "(a{sv})"
        );
        assert_eq!(
            build_select_devices_params(&sess, "tok", Some("restore"))
                .type_()
                .as_str(),
            "(oa{sv})"
        );
        assert_eq!(
            build_request_clipboard_params(&sess).type_().as_str(),
            "(oa{sv})"
        );
        assert_eq!(
            build_start_params(&sess, "", "tok").type_().as_str(),
            "(osa{sv})"
        );
        assert_eq!(
            build_set_selection_params(&sess, &["text/plain".into()])
                .type_()
                .as_str(),
            "(oa{sv})"
        );
        assert_eq!(
            build_selection_write_params(&sess, 7).type_().as_str(),
            "(ou)"
        );
        assert_eq!(
            build_selection_write_done_params(&sess, 7, true)
                .type_()
                .as_str(),
            "(oub)"
        );
        assert_eq!(
            build_selection_read_params(&sess, "text/plain")
                .type_()
                .as_str(),
            "(os)"
        );
        assert_eq!(
            build_notify_keysym_params(&sess, 0xffe1, 1)
                .type_()
                .as_str(),
            "(oa{sv}iu)"
        );
        assert_eq!(
            build_list_shortcuts_params(&sess, "tok").type_().as_str(),
            "(oa{sv})"
        );
        assert_eq!(
            build_configure_shortcuts_params(&sess, "").type_().as_str(),
            "(osa{sv})"
        );
        assert_eq!(
            build_bind_shortcuts_params(&sess, &SHORTCUT_SPECS, "", "tok")
                .type_()
                .as_str(),
            "(oa(sa{sv})sa{sv})"
        );
        Ok(())
    }

    #[test]
    fn dbus_signal_and_handle_decoders_round_trip_wire_types() -> Result<(), glib::BoolError> {
        let sess = ObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_1/s")?;

        // Request::Response (ua{sv})
        let res_dict = glib::VariantDict::new(None);
        res_dict.insert("session_handle", sess.as_str());
        let resp_wire = (0u32, &res_dict).to_variant();
        assert_eq!(resp_wire.type_().as_str(), "(ua{sv})");
        let (code, parsed_dict) = decode_response(&resp_wire)
            .ok_or_else(|| glib::bool_error!("Response decode failed"))?;
        assert_eq!(code, 0);
        assert_eq!(
            parsed_dict
                .lookup::<String>("session_handle")
                .ok()
                .flatten(),
            Some(sess.as_str().to_owned())
        );

        // Clipboard::SelectionOwnerChanged (oa{sv}) with mime_types as (as)
        let owner_dict = glib::VariantDict::new(None);
        owner_dict.insert("session_is_owner", false);
        owner_dict.insert("mime_types", (vec!["text/plain".to_owned()],));
        let owner_wire = (&sess, &owner_dict).to_variant();
        assert_eq!(owner_wire.type_().as_str(), "(oa{sv})");
        let (owner_path, owner_parsed) = decode_owner_changed(&owner_wire)
            .ok_or_else(|| glib::bool_error!("SelectionOwnerChanged decode failed"))?;
        assert_eq!(owner_path.as_str(), sess.as_str());
        assert_eq!(parse_mime_types(&owner_parsed), vec!["text/plain"]);

        // GlobalShortcuts::Activated / Deactivated (osta{sv})
        let ev_dict = glib::VariantDict::new(None);
        let ev_wire = (&sess, "hold", 12345u64, &ev_dict).to_variant();
        assert_eq!(ev_wire.type_().as_str(), "(osta{sv})");
        let (ev_path, ev_id) = decode_shortcut_event(&ev_wire)
            .ok_or_else(|| glib::bool_error!("Activated decode failed"))?;
        assert_eq!(ev_path.as_str(), sess.as_str());
        assert_eq!(ev_id, "hold");

        // GlobalShortcuts::ShortcutsChanged (oa(sa{sv}))
        let props = glib::VariantDict::new(None);
        props.insert("description", "Hold to talk");
        props.insert("trigger_description", "F9");
        let list: Vec<(String, glib::VariantDict)> = vec![("hold".into(), props)];
        let changed_wire = (&sess, list).to_variant();
        assert_eq!(changed_wire.type_().as_str(), "(oa(sa{sv}))");
        let (ch_path, shortcuts) = decode_shortcuts_changed(&changed_wire)
            .ok_or_else(|| glib::bool_error!("ShortcutsChanged decode failed"))?;
        assert_eq!(ch_path.as_str(), sess.as_str());
        assert_eq!(
            shortcuts,
            vec![BoundShortcut {
                id: "hold".into(),
                description: "Hold to talk".into(),
                trigger: "F9".into(),
            }]
        );

        // SelectionWrite / SelectionRead (h)
        let handle_wire = (Handle(3),).to_variant();
        assert_eq!(handle_wire.type_().as_str(), "(h)");
        assert_eq!(decode_fd_handle(&handle_wire), Some(3));
        assert!(super::authorized_has_keyboard(1));
        assert!(super::authorized_has_keyboard(3));
        assert!(!super::authorized_has_keyboard(0));
        assert!(!super::authorized_has_keyboard(2));
        assert!(super::mime_matches(
            "text/plain;charset=utf-8",
            "text/plain;charset=utf-8"
        ));
        assert!(super::mime_matches(
            "text/plain",
            "text/plain;charset=utf-8"
        ));
        assert!(!super::mime_matches("text/plain", "image/png"));
        assert!(!super::mime_matches(
            "image/png",
            "text/plain;charset=utf-8"
        ));
        Ok(())
    }
}
