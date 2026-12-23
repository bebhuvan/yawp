//! Long-form writing as plain Markdown files in a folder you own (default
//! `~/Documents/yawp`, or point it straight at an Obsidian vault subfolder).
//! One level of folders (`Journal/`, `Blog/`, `Book/`) maps directly to
//! subdirectories on disk — zero database, zero lock-in.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::save;

/// A Markdown page found in the pages folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub path: PathBuf,
    /// Optional one-level folder name (e.g. `"Journal"`, `"Book"`).
    pub folder: Option<String>,
    /// File stem without `.md`.
    pub title: String,
    /// Last-modified time in seconds since 1970.
    pub modified: i64,
}

/// Default folder for long-form pages: `~/Documents/yawp`.
///
/// # Errors
/// When `HOME` is unset or not an absolute path.
pub fn default_root() -> io::Result<PathBuf> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    Ok(home.join("Documents").join("yawp"))
}

/// Lists all `.md` pages in `root` and its immediate non-hidden subdirectories,
/// newest-modified first. A missing root returns an empty list.
///
/// # Errors
/// When `root` exists but cannot be read.
pub fn list(root: &Path) -> io::Result<Vec<Page>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut pages = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_file() {
            if let Some(page) = page_from_file(&path, None) {
                pages.push(page);
            }
        } else if kind.is_dir() {
            collect_folder(&path, name, &mut pages);
        }
    }
    pages.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(pages)
}

fn collect_folder(dir: &Path, folder: &str, out: &mut Vec<Page>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if entry.file_type().is_ok_and(|k| k.is_file())
            && let Some(page) = page_from_file(&path, Some(folder.to_owned()))
        {
            out.push(page);
        }
    }
}

fn page_from_file(path: &Path, folder: Option<String>) -> Option<Page> {
    if path.extension().is_none_or(|ext| ext != "md") {
        return None;
    }
    let title = path.file_stem()?.to_str()?.to_owned();
    let modified = fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    Some(Page {
        path: path.to_owned(),
        folder,
        title,
        modified,
    })
}

/// Builds a safe path for a page under `root`, refusing path traversal.
///
/// # Errors
/// When `title` (or `folder`, if given) is empty or contains path separators.
pub fn page_path(root: &Path, folder: Option<&str>, title: &str) -> io::Result<PathBuf> {
    let title = clean_segment(title)?;
    let dir = match folder.map(str::trim).filter(|f| !f.is_empty()) {
        Some(folder) => root.join(clean_segment(folder)?),
        None => root.to_owned(),
    };
    Ok(dir.join(format!("{title}.md")))
}

/// Path for today's daily journal page: `<root>/Journal/<YYYY-MM-DD>.md`.
///
/// # Errors
/// When `date` is invalid.
pub fn today_journal_path(root: &Path, date: &str) -> io::Result<PathBuf> {
    page_path(root, Some("Journal"), date)
}

fn clean_segment(raw: &str) -> io::Result<&str> {
    let s = raw.trim();
    if s.is_empty()
        || s == "."
        || s == ".."
        || s.starts_with('.')
        || s.contains('/')
        || s.contains('\\')
        || s.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid page or folder name: '{raw}'"),
        ));
    }
    Ok(s)
}

/// Reads a page's Markdown contents. Missing files read as empty.
///
/// # Errors
/// When the file exists but cannot be read.
pub fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// When the file last changed; `None` while it does not exist.
pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// A free name beside `path` for a second version of it.
pub fn copy_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut n = 1;
    loop {
        let copy = path.with_file_name(format!("{stem} (yawp {n}).md"));
        if !copy.exists() {
            return copy;
        }
        n += 1;
    }
}

/// Atomically writes `content` to `path`, creating parent folders as needed.
///
/// # Errors
/// When the file cannot be written.
pub fn write(path: &Path, content: &str) -> io::Result<()> {
    save::replace(path, content.as_bytes())
}

/// `note` as it goes at the end of `text`: a paragraph of its own.
pub fn as_paragraph(text: &str, note: &str) -> String {
    let gap = match text {
        _ if text.trim().is_empty() => "",
        _ if text.ends_with("\n\n") => "",
        _ if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    format!("{gap}{}\n", note.trim())
}

/// Adds `note` to the end of the page at `path` and returns the page's text.
///
/// # Errors
/// When the page cannot be read or written.
pub fn append_paragraph(path: &Path, note: &str) -> io::Result<String> {
    let mut text = read(path)?;
    text.push_str(&as_paragraph(&text, note));
    write(path, &text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(label: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("yawp-pages-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_note_becomes_a_paragraph_of_its_own() {
        assert_eq!(as_paragraph("", " Note. "), "Note.\n");
        assert_eq!(as_paragraph("Text", "Note."), "\n\nNote.\n");
        assert_eq!(as_paragraph("Text\n", "Note."), "\nNote.\n");
        assert_eq!(as_paragraph("Text\n\n", "Note."), "Note.\n");
    }

    #[test]
    fn appends_paragraphs_and_lists_folders_without_hidden_dirs() -> io::Result<()> {
        let root = temp("list");
        let journal = today_journal_path(&root, "2026-12-13")?;
        let text = append_paragraph(&journal, "First thought.")?;
        assert_eq!(text, "First thought.\n");
        let text = append_paragraph(&journal, "Second thought.")?;
        assert_eq!(text, "First thought.\n\nSecond thought.\n");

        let chapter = page_path(&root, Some("Book"), "Chapter 1")?;
        write(&chapter, "# Chapter 1\n")?;

        // Hidden Obsidian metadata directory must be ignored.
        fs::create_dir_all(root.join(".obsidian"))?;
        fs::write(root.join(".obsidian/config.md"), "ignore")?;

        let found = list(&root)?;
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .any(|p| p.folder.as_deref() == Some("Journal") && p.title == "2026-12-13")
        );
        assert!(
            found
                .iter()
                .any(|p| p.folder.as_deref() == Some("Book") && p.title == "Chapter 1")
        );
        fs::remove_dir_all(root)
    }

    #[test]
    fn a_page_changed_elsewhere_can_be_told_and_kept_apart() -> io::Result<()> {
        let root = temp("copy");
        let page = page_path(&root, None, "Plan")?;
        assert_eq!(modified(&page), None);
        write(&page, "mine")?;
        let seen = modified(&page);
        assert!(seen.is_some());
        fs::File::options()
            .write(true)
            .open(&page)?
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(5))?;
        assert_ne!(modified(&page), seen);
        let copy = copy_path(&page);
        assert_eq!(copy, root.join("Plan (yawp 1).md"));
        write(&copy, "mine")?;
        assert_eq!(copy_path(&page), root.join("Plan (yawp 2).md"));
        fs::remove_dir_all(root)
    }

    #[test]
    fn refuses_path_traversal_in_names() {
        let root = Path::new("/tmp/pages");
        assert!(page_path(root, None, "../etc/passwd").is_err());
        assert!(page_path(root, Some(".."), "note").is_err());
        assert!(page_path(root, Some(".obsidian"), "note").is_err());
        assert!(page_path(root, None, "   ").is_err());
    }
}
