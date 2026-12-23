//! Writing the user's files so that a crash or full disk never leaves one half
//! written, and nobody else on the machine can read them.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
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

/// Copies a file that could not be fully read beside itself, as
/// `NAME.damaged`, `NAME.damaged-2`, …, never overwriting an earlier copy;
/// returns where the copy went. The caller may then repair `path`.
///
/// # Errors
/// When the file cannot be read or the copy written.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let contents = fs::read(path)?;
    for n in 1_u32.. {
        let suffix = if n == 1 {
            "damaged".to_owned()
        } else {
            format!("damaged-{n}")
        };
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(suffix);
        let copy = PathBuf::from(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&copy)
        {
            Ok(mut file) => {
                file.write_all(&contents)?;
                file.sync_all()?;
                return Ok(copy);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name for a damaged copy"))
}

/// Deletes every copy [`set_aside`] made of `path`.
///
/// # Errors
/// When the folder cannot be read or a copy cannot be deleted.
pub fn remove_set_aside(path: &Path) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(());
    };
    let prefix = format!("{}.damaged", name.to_string_lossy());
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn damaged_copies_never_overwrite_each_other() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("yawp-aside-{}", std::process::id()));
        let path = dir.join("history.jsonl");
        replace(&path, b"one")?;
        let first = set_aside(&path)?;
        replace(&path, b"two")?;
        let second = set_aside(&path)?;
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(&first)?, "one");
        assert_eq!(fs::read_to_string(&second)?, "two");
        // "Delete all" must take the copies too, and nothing else.
        remove_set_aside(&path)?;
        assert!(!first.exists() && !second.exists() && path.exists());
        fs::remove_dir_all(dir)
    }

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
