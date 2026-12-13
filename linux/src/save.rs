//! Writing the user's files so that a crash or full disk never leaves one half
//! written, and nobody else on the machine can read them.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

/// Opens `path` for appending, creating it readable by the user alone.
///
/// # Errors
/// When the directory cannot be created or the file opened.
pub fn append(path: &Path) -> io::Result<fs::File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
}

/// Replaces `path` with `contents` in one step: the old file stays whole until
/// the new one is complete on disk.
///
/// # Errors
/// When the directory cannot be created or the file written or renamed.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other(format!("{} has no directory", path.display())))?;
    fs::create_dir_all(dir)?;
    let staging = path.with_extension("saving");
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&staging)?;
    file.write_all(contents)?;
    file.sync_all()?;
    fs::rename(&staging, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn replaced_and_appended_files_are_private() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-save-{}", std::process::id()));
        let path = dir.join("nested/file.txt");
        replace(&path, b"first")?;
        replace(&path, b"second")?;
        assert_eq!(fs::read_to_string(&path)?, "second");
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        let log = dir.join("log.txt");
        append(&log)?.write_all(b"a")?;
        assert_eq!(fs::metadata(&log)?.permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(dir)
    }
}
