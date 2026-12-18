//! Where yawp keeps things, following the XDG base-directory specification,
//! which says empty or relative values must be ignored.

use std::{env, io, path::PathBuf};

fn absolute(var: &str) -> Option<PathBuf> {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Private to the user (mode 0700); there is deliberately no fallback to a
/// shared directory, where other users could reach the socket.
pub fn runtime_dir() -> io::Result<PathBuf> {
    absolute("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set to an absolute path"))
}

pub fn socket() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("yawp.sock"))
}

/// Held for the daemon's lifetime, so only one daemon can own the socket.
pub fn lock() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("yawp.lock"))
}

fn data() -> io::Result<PathBuf> {
    let data = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
        .ok_or_else(|| io::Error::other("neither XDG_DATA_HOME nor HOME is an absolute path"))?;
    Ok(data.join("yawp"))
}

/// Installed models, one directory each; `scripts/bench` reads the same place.
pub fn models() -> io::Result<PathBuf> {
    Ok(data()?.join("models"))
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
