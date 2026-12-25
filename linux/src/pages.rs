//! Long-form writing as plain Markdown files in a folder you own (default
//! `~/Documents/yawp`, or point it straight at an Obsidian vault subfolder).
//! One level of folders (`Journal/`, `Blog/`, `Book/`) maps directly to
//! subdirectories on disk — zero database, zero lock-in.

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gtk::glib;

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
    /// The first line of its text, without Markdown's marks.
    pub preview: String,
}

/// The folder that keeps one page for each day.
pub const JOURNAL: &str = "Journal";
/// The name of a page nobody has named yet.
pub const UNTITLED: &str = "Untitled";
/// How much of a page is read to find its first line.
const PREVIEW_BYTES: u64 = 2048;
/// A file name may have 255 bytes; this leaves room for a number and `.saving`.
const TITLE_BYTES: usize = 200;

/// The pages folder as typed in Preferences. `~` is the home folder, as the
/// description there writes it, and so is where a path without a start begins:
/// taken literally, either would put pages in a folder nobody looks in.
///
/// # Errors
/// When the path needs `HOME` and it is unset or not an absolute path.
pub fn root_from(typed: &str) -> io::Result<PathBuf> {
    let rest = match typed.strip_prefix('~') {
        Some("") => "",
        Some(rest) if rest.starts_with('/') => rest.trim_start_matches('/'),
        _ => typed,
    };
    if Path::new(rest).is_absolute() {
        Ok(PathBuf::from(rest))
    } else {
        Ok(home()?.join(rest))
    }
}

/// Default folder for long-form pages: `~/Documents/yawp`.
///
/// # Errors
/// When `HOME` is unset or not an absolute path.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(home()?.join("Documents").join("yawp"))
}

fn home() -> io::Result<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))
}

/// Where yawp 1.0.0 put the pages of a folder typed as `typed`, if some are still there
/// and `root` is not it: it took `~` literally and began at `started_in`.
pub fn left_behind(typed: &str, root: &Path, started_in: &Path) -> Option<PathBuf> {
    let old = started_in.join(typed);
    let has_pages = old != root && list(&old).is_ok_and(|pages| !pages.is_empty());
    has_pages.then_some(old)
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
    let hidden = path.file_name()?.as_encoded_bytes().starts_with(b".");
    if hidden || path.extension().is_none_or(|ext| ext != "md") {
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
        preview: preview(&beginning(path), &title),
        title,
        modified,
    })
}

/// The start of a file for its preview. One that cannot be read has none; it
/// is still listed, and opening it says why.
fn beginning(path: &Path) -> String {
    let mut bytes = Vec::new();
    match fs::File::open(path).and_then(|file| file.take(PREVIEW_BYTES).read_to_end(&mut bytes)) {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// The first line that says something: not the properties Obsidian keeps at the
/// top, nor a heading that repeats the title.
fn preview(text: &str, title: &str) -> String {
    let body = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(text, |(_, body)| body);
    body.lines()
        .map(|line| {
            line.trim_start_matches(['#', '>', '-', '*', ' ', '\t'])
                .trim()
        })
        .find(|line| !line.is_empty() && *line != title)
        .unwrap_or_default()
        .to_owned()
}

/// `typed` as a page's name: what a file name cannot hold is left out or
/// replaced. `None` when nothing is left.
pub fn file_title(typed: &str) -> Option<String> {
    let mut title: String = typed
        .chars()
        .map(|c| if "/\\".contains(c) { '-' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    while title.len() > TITLE_BYTES {
        title.pop();
    }
    let title = title.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let title = title.trim_end();
    (!title.is_empty()).then(|| title.to_owned())
}

/// Whether `title` is one yawp gave: "Untitled", "Untitled 2" and so on.
pub fn is_untitled(title: &str) -> bool {
    title.strip_prefix(UNTITLED).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix(' ')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// A path in `dir` for a page called `title`, with a number after it if that
/// name is taken, so a page never opens or replaces another.
pub fn free_path(dir: &Path, title: &str) -> PathBuf {
    let first = dir.join(format!("{title}.md"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let path = dir.join(format!("{title} {n}.md"));
        if !path.exists() {
            return path;
        }
        n += 1;
    }
}

/// Gives the page at `path` the name `title` and returns where it is now. A page
/// not written yet only changes the name it will have.
///
/// # Errors
/// When the file cannot be renamed.
pub fn rename(path: &Path, title: &str) -> io::Result<PathBuf> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("the page has no folder"))?;
    let renamed = free_path(dir, title);
    if path.exists() {
        fs::rename(path, &renamed)?;
    }
    Ok(renamed)
}

/// The folders in `root`, empty ones too, by name.
///
/// # Errors
/// When `root` exists but cannot be read.
pub fn folders(root: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string()
            && !name.starts_with('.')
            && entry.file_type()?.is_dir()
        {
            names.push(name);
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

/// A folder's place in `root` for a name as typed, refusing one that is taken.
fn new_folder(root: &Path, typed: &str) -> io::Result<(PathBuf, String)> {
    let name = file_title(typed)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it needs a name"))?;
    // The app makes it when it is needed; its entries go by day, and it cannot be renamed.
    if name.eq_ignore_ascii_case(JOURNAL) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("“{JOURNAL}” is kept for your days"),
        ));
    }
    let path = root.join(&name);
    if path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("“{name}” is already there"),
        ));
    }
    Ok((path, name))
}

/// Makes an empty folder and returns its name.
///
/// # Errors
/// When the name is empty or taken, or the folder cannot be made.
pub fn create_folder(root: &Path, typed: &str) -> io::Result<String> {
    let (path, name) = new_folder(root, typed)?;
    fs::create_dir_all(path)?;
    Ok(name)
}

/// Renames a folder with all that is in it and returns its new name.
///
/// # Errors
/// When the name is empty or taken, or the folder cannot be renamed.
pub fn rename_folder(root: &Path, folder: &str, typed: &str) -> io::Result<String> {
    let (path, name) = new_folder(root, typed)?;
    fs::rename(root.join(clean_segment(folder)?), path)?;
    Ok(name)
}

/// Deletes a folder and keeps its pages, without a folder.
///
/// # Errors
/// When anything but pages is in it, which is then left alone, or when a page
/// or the folder cannot be moved or removed.
pub fn delete_folder(root: &Path, folder: &str) -> io::Result<()> {
    let dir = root.join(clean_segment(folder)?);
    let mut found = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() || page_from_file(&entry.path(), None).is_none() {
            return Err(io::Error::other(format!(
                "it also holds “{}”, which is not a page",
                entry.file_name().to_string_lossy()
            )));
        }
        found.push(entry.path());
    }
    for page in found {
        move_page(root, &page, None)?;
    }
    // Only ever an empty one: anything that came meanwhile stays.
    fs::remove_dir(dir)
}

/// Moves the page at `path` into `folder`, or out of any, and returns where it is
/// now. If its name is taken there it gets a number.
///
/// # Errors
/// When the file cannot be moved.
pub fn move_page(root: &Path, path: &Path, folder: Option<&str>) -> io::Result<PathBuf> {
    let dir = match folder {
        Some(folder) => root.join(clean_segment(folder)?),
        None => root.to_owned(),
    };
    if path.parent() == Some(&dir) {
        return Ok(path.to_owned());
    }
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let moved = free_path(&dir, &title);
    // One not written yet only changes where it will be.
    if path.exists() {
        fs::create_dir_all(&dir)?;
        fs::rename(path, &moved)?;
    }
    Ok(moved)
}

/// How many words name a page made from something said.
const TITLE_WORDS: usize = 6;

/// A name for a page made from `text`: its first words.
pub fn title_from(text: &str) -> String {
    let first = text.lines().find(|line| !line.trim().is_empty());
    let words: Vec<&str> = first
        .unwrap_or_default()
        .split_whitespace()
        .take(TITLE_WORDS)
        .collect();
    let title = words.join(" ");
    file_title(title.trim_end_matches(['.', ',', ';', ':', '!', '?']))
        .unwrap_or_else(|| UNTITLED.to_owned())
}

/// Makes a page in `folder` of something said at `at` (seconds since 1970) and
/// returns its path. It keeps that time, so it stays where it was on Home.
///
/// # Errors
/// When the file cannot be written.
pub fn from_dictation(root: &Path, folder: &str, text: &str, at: i64) -> io::Result<PathBuf> {
    let path = free_path(&root.join(clean_segment(folder)?), &title_from(text));
    write(&path, &as_paragraph("", text))?;
    let said = UNIX_EPOCH + Duration::from_secs(u64::try_from(at).unwrap_or(0));
    // Not every disk can. The page is written, so failing now would leave it there twice.
    let dated = fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_modified(said));
    if let Err(e) = dated {
        eprintln!("yawp: {} keeps today's time: {e}", path.display());
    }
    Ok(path)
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
    page_path(root, Some(JOURNAL), date)
}

/// The year, month and day a journal entry is for; `None` for any other page.
pub fn journal_day(folder: Option<&str>, title: &str) -> Option<(i32, i32, i32)> {
    let dashes = |(at, b): (usize, u8)| (b == b'-') == matches!(at, 4 | 7);
    let digits = title.bytes().all(|b| b == b'-' || b.is_ascii_digit());
    if folder != Some(JOURNAL)
        || title.len() != 10
        || !digits
        || !title.bytes().enumerate().all(dashes)
    {
        return None;
    }
    let part = |range: std::ops::Range<usize>| title.get(range)?.parse().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    glib::DateTime::from_utc(year, month, day, 0, 0, 0.0).ok()?;
    Some((year, month, day))
}

/// Puts the pages of the journal in order: the latest day first, whenever each
/// was last written, then the pages that are not a day's.
pub fn sort_journal(pages: &mut [Page]) {
    pages.sort_by_key(|page| std::cmp::Reverse(journal_day(page.folder.as_deref(), &page.title)));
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

/// Where spoken words go in a page, in characters: `insert` takes the place of
/// `start..end`, and the cursor is left at `caret`.
#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub insert: String,
    pub caret: usize,
}

/// Fits `note` into `text` over the selection `start..end`, or at the cursor
/// when both are the same. At the end of the page, or on an empty line, it is a
/// paragraph of its own; elsewhere it joins the sentence around it.
/// `PageEdits.kt` follows the same rules on the phone.
pub fn place(text: &str, start: usize, end: usize, note: &str) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let end = end.min(chars.len());
    let mut start = start.min(end);
    let mut stop = end;
    // Space around a selection belongs to the text around it: a selected line
    // often includes its line break, and losing that would join two paragraphs.
    while stop > start && chars[stop - 1].is_whitespace() {
        stop -= 1;
    }
    while start < stop && chars[start].is_whitespace() {
        start += 1;
    }
    let (before, after) = (&chars[..start], &chars[stop..]);
    let replacing = start < stop;
    let note = note.trim();

    if !replacing && after.iter().all(|c| c.is_whitespace()) {
        let insert = as_paragraph(text, note);
        return Edit {
            start: chars.len(),
            end: chars.len(),
            caret: chars.len() + insert.chars().count(),
            insert,
        };
    }

    let rest_of_line = || after.iter().take_while(|c| **c != '\n');
    let on_empty_line = before
        .iter()
        .rev()
        .take_while(|c| **c != '\n')
        .chain(rest_of_line())
        .all(|c| c.is_whitespace());
    let (lead, trail) = if replacing {
        ("", "")
    } else if on_empty_line {
        let first = before.iter().all(|c| c.is_whitespace());
        (
            if first || before.ends_with(&['\n', '\n']) {
                ""
            } else {
                "\n"
            },
            if after.starts_with(&['\n', '\n']) {
                ""
            } else if after.starts_with(&['\n']) {
                "\n"
            } else {
                "\n\n"
            },
        )
    } else {
        let opens = |c: char| "([{“‘«".contains(c);
        (
            if before
                .last()
                .is_some_and(|c| !c.is_whitespace() && !opens(*c))
            {
                " "
            } else {
                ""
            },
            if after
                .first()
                .is_some_and(|c| c.is_alphanumeric() || opens(*c))
            {
                " "
            } else {
                ""
            },
        )
    };
    // The model ends every phrase with a full stop, even one in mid-sentence.
    let sentence_goes_on = rest_of_line()
        .find(|c| !c.is_whitespace())
        .is_some_and(|c| c.is_lowercase() || ",;:.!?".contains(*c));
    let note = match note.strip_suffix('.') {
        Some(phrase) if sentence_goes_on && !phrase.ends_with('.') => phrase,
        _ => note,
    };
    Edit {
        start,
        end: stop,
        insert: format!("{lead}{note}{trail}"),
        caret: start + lead.chars().count() + note.chars().count(),
    }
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
    fn a_pages_folder_typed_from_home_is_found_there() -> io::Result<()> {
        let home = home()?;
        for (typed, meant) in [
            ("~", home.clone()),
            ("~/", home.clone()),
            ("~/Documents/vault", home.join("Documents/vault")),
            ("Documents/vault", home.join("Documents/vault")),
            ("~notes", home.join("~notes")),
            ("/srv/vault", PathBuf::from("/srv/vault")),
        ] {
            assert_eq!(root_from(typed)?, meant, "{typed}");
        }
        Ok(())
    }

    #[test]
    fn pages_an_older_yawp_put_in_a_folder_called_tilde_are_noticed() -> io::Result<()> {
        let started_in = temp("tilde");
        let root = started_in.join("vault");
        let old = started_in.join("~/vault");
        fs::create_dir_all(&old)?;
        assert_eq!(left_behind("~/vault", &root, &started_in), None);
        fs::write(old.join("Plan.md"), "words")?;
        assert_eq!(left_behind("~/vault", &root, &started_in), Some(old));
        fs::create_dir_all(&root)?;
        fs::write(root.join("Plan.md"), "words")?;
        assert_eq!(left_behind("vault", &root, &started_in), None);
        fs::remove_dir_all(started_in)
    }

    #[test]
    fn a_page_is_shown_by_its_first_words() {
        assert_eq!(
            preview("# Plan\n\nFirst *words*.\nMore", "Plan"),
            "First *words*."
        );
        assert_eq!(preview("---\ntags: a\n---\n\n## Why\n", "Plan"), "Why");
        assert_eq!(preview("- one\n- two", "Plan"), "one");
        assert_eq!(preview("# Plan\n\n", "Plan"), "");
    }

    #[test]
    fn any_title_becomes_a_file_name() {
        assert_eq!(file_title(" 9/11 notes ").as_deref(), Some("9-11 notes"));
        assert_eq!(file_title("../up").as_deref(), Some("-up"));
        assert_eq!(file_title(".hidden").as_deref(), Some("hidden"));
        assert_eq!(file_title(" . "), None);
        // Cut between letters, which take three bytes each here.
        assert_eq!(file_title(&"य".repeat(200)).map(|t| t.len()), Some(198));
        assert!(is_untitled("Untitled") && is_untitled("Untitled 12"));
        assert!(!is_untitled("Untitled thoughts") && !is_untitled("Untitled "));
    }

    #[test]
    fn naming_a_page_never_replaces_another() -> io::Result<()> {
        let root = temp("rename");
        let first = free_path(&root, UNTITLED);
        write(&first, "one")?;
        let second = free_path(&root, UNTITLED);
        assert_eq!(second, root.join("Untitled 2.md"));
        // Not written yet: only the name changes.
        assert_eq!(rename(&second, "Plan")?, root.join("Plan.md"));
        assert!(!root.join("Plan.md").exists());
        write(&root.join("Plan.md"), "two")?;
        assert_eq!(rename(&first, "Plan")?, root.join("Plan 2.md"));
        assert_eq!(read(&root.join("Plan.md"))?, "two");
        assert_eq!(read(&root.join("Plan 2.md"))?, "one");
        assert!(!first.exists());
        fs::remove_dir_all(root)
    }

    #[test]
    fn folders_are_made_renamed_and_deleted_without_losing_a_page() -> io::Result<()> {
        let root = temp("folders");
        assert_eq!(folders(&root)?, Vec::<String>::new());
        assert_eq!(create_folder(&root, " Trip/2026 ")?, "Trip-2026");
        assert!(create_folder(&root, "Trip-2026").is_err());
        assert!(create_folder(&root, " .. ").is_err());
        assert!(create_folder(&root, "journal").is_err());
        fs::create_dir(root.join(".obsidian"))?;
        create_folder(&root, "book")?;
        assert_eq!(folders(&root)?, ["book", "Trip-2026"]);

        write(&root.join("Plan.md"), "outside")?;
        write(&root.join("book/Plan.md"), "inside")?;
        // A name that is taken is refused, with everything where it was.
        assert!(rename_folder(&root, "book", "Trip-2026").is_err());
        assert_eq!(rename_folder(&root, "book", "Novel")?, "Novel");
        assert!(rename_folder(&root, "../elsewhere", "x").is_err());

        write(&root.join("Novel/cover.png"), "")?;
        assert!(delete_folder(&root, "Novel").is_err());
        assert_eq!(read(&root.join("Novel/Plan.md"))?, "inside");
        fs::rename(root.join("Novel/cover.png"), root.join("Novel/.draft.md"))?;
        assert!(delete_folder(&root, "Novel").is_err());
        fs::remove_file(root.join("Novel/.draft.md"))?;
        delete_folder(&root, "Novel")?;
        assert_eq!(folders(&root)?, ["Trip-2026"]);
        assert_eq!(read(&root.join("Plan.md"))?, "outside");
        assert_eq!(read(&root.join("Plan 2.md"))?, "inside");
        fs::remove_dir_all(root)
    }

    #[test]
    fn pages_move_between_folders_and_never_onto_another() -> io::Result<()> {
        let root = temp("move");
        write(&root.join("Plan.md"), "one")?;
        write(&root.join("Book/Plan.md"), "two")?;
        let moved = move_page(&root, &root.join("Plan.md"), Some("Book"))?;
        assert_eq!(moved, root.join("Book/Plan 2.md"));
        assert_eq!(read(&moved)?, "one");
        assert_eq!(read(&root.join("Book/Plan.md"))?, "two");
        // Already there: nothing changes, not even its name.
        assert_eq!(move_page(&root, &moved, Some("Book"))?, moved);
        assert_eq!(move_page(&root, &moved, None)?, root.join("Plan 2.md"));
        fs::remove_dir_all(root)
    }

    #[test]
    fn something_said_becomes_a_page_of_the_same_time() -> io::Result<()> {
        assert_eq!(title_from("Call mum."), "Call mum");
        assert_eq!(
            title_from("\nBuy eggs, milk and/or bread today, please.\nMore"),
            "Buy eggs, milk and-or bread today"
        );
        assert_eq!(title_from("..."), UNTITLED);
        let root = temp("said");
        from_dictation(&root, "Shopping", "Buy eggs.", 1_700_000_000)?;
        let found = list(&root)?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder.as_deref(), Some("Shopping"));
        assert_eq!(found[0].modified, 1_700_000_000);
        assert_eq!(read(&found[0].path)?, "Buy eggs.\n");
        fs::remove_dir_all(root)
    }

    #[test]
    fn a_note_becomes_a_paragraph_of_its_own() {
        assert_eq!(as_paragraph("", " Note. "), "Note.\n");
        assert_eq!(as_paragraph("Text", "Note."), "\n\nNote.\n");
        assert_eq!(as_paragraph("Text\n", "Note."), "\nNote.\n");
        assert_eq!(as_paragraph("Text\n\n", "Note."), "Note.\n");
    }

    /// The page after speaking `note` where `[` and `]` (or one `|`) stand in `page`,
    /// with `|` where the cursor is left.
    fn spoken(page: &str, note: &str) -> String {
        let until = |marks: &str| page.chars().take_while(|c| !marks.contains(*c)).count();
        let start = until("[|");
        let end = if page.contains(']') {
            until("]") - 1
        } else {
            start
        };
        let text: String = page.chars().filter(|c| !"[]|".contains(*c)).collect();
        let edit = place(&text, start, end, note);
        let mut chars: Vec<char> = text.chars().collect();
        chars.splice(edit.start..edit.end, edit.insert.chars());
        chars.insert(edit.caret, '|');
        chars.into_iter().collect()
    }

    #[test]
    fn words_go_where_the_cursor_is() {
        // The end of the page is a new paragraph, as it always was.
        assert_eq!(spoken("|", "Note."), "Note.\n|");
        assert_eq!(spoken("One.|", "Note."), "One.\n\nNote.\n|");
        assert_eq!(spoken("One.|\n", "Note."), "One.\n\nNote.\n|");
        // Within a paragraph the words join it.
        assert_eq!(spoken("One.|\n\nTwo.", "Note."), "One. Note.|\n\nTwo.");
        assert_eq!(spoken("One.\n\n|Two.", "Note."), "One.\n\nNote.| Two.");
        assert_eq!(spoken("One. | Two.", "Note."), "One. Note.| Two.");
        assert_eq!(spoken("a (|) b", "Note"), "a (Note|) b");
        assert_eq!(spoken("नमस्ते|\nx", "दुनिया"), "नमस्ते दुनिया|\nx");
        // An empty line becomes a paragraph, apart from its neighbours.
        assert_eq!(spoken("One.\n|\nTwo.", "Note."), "One.\n\nNote.|\n\nTwo.");
        assert_eq!(
            spoken("One.\n\n|\n\nTwo.", "Note."),
            "One.\n\nNote.|\n\nTwo."
        );
    }

    #[test]
    fn words_spoken_over_a_selection_replace_it() {
        assert_eq!(spoken("One. [Two.] Three.", "New."), "One. New.| Three.");
        assert_eq!(spoken("One. [Two.]", "New."), "One. New.|");
        assert_eq!(spoken("a **[b]** c", "New"), "a **New|** c");
        // The line break selected with a line stays.
        assert_eq!(
            spoken("One.\n\n[Two.\n]\nThree.", "New."),
            "One.\n\nNew.|\n\nThree."
        );
        assert_eq!(spoken("One[ ]two", "new"), "One new| two");
    }

    #[test]
    fn a_full_stop_is_dropped_where_the_sentence_goes_on() {
        assert_eq!(spoken("the [quick] fox", "slow red."), "the slow red| fox");
        assert_eq!(spoken("the [fox].", "wolf."), "the wolf|.");
        assert_eq!(spoken("the [fox] ran", "wolf..."), "the wolf...| ran");
        assert_eq!(spoken("the [fox] Ran", "wolf."), "the wolf.| Ran");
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
    fn the_journal_goes_by_day_not_by_last_change() {
        let page = |folder: Option<&str>, title: &str| Page {
            path: PathBuf::new(),
            folder: folder.map(Into::into),
            title: title.into(),
            modified: 0,
            preview: String::new(),
        };
        let journal = Some(JOURNAL);
        let mut pages = ["Loose idea", "2025-12-31", "2026-12-24", "2026-01-02"]
            .map(|title| page(journal, title));
        sort_journal(&mut pages);
        assert_eq!(
            pages.map(|page| page.title),
            ["2026-12-24", "2026-01-02", "2025-12-31", "Loose idea"]
        );
        assert_eq!(journal_day(journal, "2026-12-24"), Some((2026, 12, 24)));
        for title in [
            "2026-12-24 2",
            "2026-12-+4",
            "20261-2-24",
            "2026-12-é",
            "2026-99-99",
        ] {
            assert_eq!(journal_day(journal, title), None, "{title}");
        }
        assert_eq!(journal_day(Some("Book"), "2026-12-24"), None);
        assert_eq!(journal_day(None, "2026-12-24"), None);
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
