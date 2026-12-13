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
fn runtime_dir() -> io::Result<PathBuf> {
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

/// Must agree with `scripts/fetch`, which installs the models.
pub fn models() -> io::Result<PathBuf> {
    let data = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
        .ok_or_else(|| io::Error::other("neither XDG_DATA_HOME nor HOME is an absolute path"))?;
    Ok(data.join("yawp/models"))
}
