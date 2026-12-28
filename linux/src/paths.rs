//! Where yawp keeps things, following the XDG base-directory specification,
//! which says empty or relative values must be ignored.

use std::{env, io, path::PathBuf};

fn absolute(var: &str) -> Option<PathBuf> {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Held for the daemon's lifetime, so only one daemon can own the socket.
pub fn lock() -> io::Result<PathBuf> {
    Ok(yawp_ctl::runtime_dir()?.join("yawp.lock"))
}

fn data_home() -> io::Result<PathBuf> {
    absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
        .ok_or_else(|| io::Error::other("neither XDG_DATA_HOME nor HOME is an absolute path"))
}

fn data() -> io::Result<PathBuf> {
    Ok(data_home()?.join("yawp"))
}

/// Where Fontconfig looks for user-installed fonts (used for the bundled typeface).
pub fn user_fonts() -> io::Result<PathBuf> {
    Ok(data_home()?.join("fonts/yawp"))
}

fn state() -> io::Result<PathBuf> {
    let state = absolute("XDG_STATE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/state")))
        .ok_or_else(|| io::Error::other("neither XDG_STATE_HOME nor HOME is an absolute path"))?;
    Ok(state.join("yawp"))
}

/// Rolling single-use restore token for the XDG `RemoteDesktop` portal (`0600`).
pub fn portal_token() -> io::Result<PathBuf> {
    Ok(state()?.join("portal-token"))
}

/// Installed models, one directory each; `scripts/bench` reads the same place.
pub fn models() -> io::Result<PathBuf> {
    Ok(data()?.join("models"))
}

/// The voice detector's model file, which every speech model needs beside it.
pub fn detector() -> io::Result<PathBuf> {
    Ok(models()?
        .join(crate::models::DETECTOR)
        .join("silero_vad.onnx"))
}

/// Past dictations, one JSON object per line, readable only by the user.
pub fn history() -> io::Result<PathBuf> {
    Ok(data()?.join("history.jsonl"))
}

/// Dictations that failed, kept as audio until tried again or deleted.
pub fn unfinished() -> io::Result<PathBuf> {
    Ok(data()?.join("unfinished"))
}

fn config() -> io::Result<PathBuf> {
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".config")))
        .ok_or_else(|| io::Error::other("neither XDG_CONFIG_HOME nor HOME is an absolute path"))
}

pub fn settings() -> io::Result<PathBuf> {
    Ok(config()?.join("yawp/settings.json"))
}

/// Where systemd looks for the user's own services.
pub fn user_services() -> io::Result<PathBuf> {
    Ok(config()?.join("systemd/user"))
}

/// Where desktops following the XDG Autostart spec look for login entries.
pub fn autostart() -> io::Result<PathBuf> {
    Ok(config()?.join("autostart"))
}
