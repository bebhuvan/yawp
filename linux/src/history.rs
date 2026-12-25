//! The history file: one JSON dictation per line, oldest first, private to the
//! user. New dictations are appended; starring, deleting and pruning rewrite the
//! file in one step. Only the app's main thread touches it.

use std::{
    fs,
    io::{self, BufRead, Write},
    path::PathBuf,
};

use yawp_core::Dictation;

use crate::{save, settings::Keep};

#[derive(Debug)]
pub struct History {
    path: PathBuf,
    items: Vec<Dictation>,
    /// Only ever grows while the app runs, so an undo can never meet a reused id.
    next_id: u64,
}

impl History {
    /// Reads the history at `path`. Lines that cannot be read are not dropped
    /// silently: the whole file is first copied aside, a warning returned, and
    /// the file rewritten with the readable lines, so the next dictation is
    /// never appended onto a line a crash cut short.
    ///
    /// # Errors
    /// When the file exists but cannot be read, or the copy cannot be made.
    pub fn open(path: PathBuf) -> io::Result<(Self, Option<String>)> {
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok((
                    Self {
                        path,
                        items: Vec::new(),
                        next_id: 1,
                    },
                    None,
                ));
            }
            Err(e) => return Err(e),
        };
        let mut items = Vec::new();
        let mut damaged = 0;
        let mut missing_newline = false;
        let mut reader = io::BufReader::new(file);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            if reader.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            missing_newline = !buf.ends_with(b"\n");
            let Ok(line) = std::str::from_utf8(&buf) else {
                damaged += 1;
                continue;
            };
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Dictation>(line) {
                Ok(item) => items.push(item),
                Err(_) => damaged += 1,
            }
        }
        items.sort_by_key(|item| item.id);
        let next_id = items.last().map_or(1, |last| last.id.saturating_add(1));
        let history = Self {
            path,
            items,
            next_id,
        };
        if damaged == 0 {
            if missing_newline {
                history.rewrite()?;
            }
            return Ok((history, None));
        }
        let copy = save::set_aside(&history.path)?;
        history.rewrite()?;
        Ok((
            history,
            Some(format!(
                "{damaged} damaged entries in history were skipped; the original file is kept at {}",
                copy.display()
            )),
        ))
    }

    /// Oldest first.
    pub fn items(&self) -> &[Dictation] {
        &self.items
    }

    /// Records a finished dictation.
    ///
    /// # Errors
    /// When the file cannot be appended to.
    pub fn add(&mut self, at: i64, seconds: f32, model: &str, text: &str) -> io::Result<Dictation> {
        self.add_entry(at, seconds, model, text, false)
    }

    /// Records a finished dictation already marked starred (for notes and
    /// recovered recordings, atomically in one append).
    ///
    /// # Errors
    /// When the file cannot be appended to.
    pub fn add_starred(
        &mut self,
        at: i64,
        seconds: f32,
        model: &str,
        text: &str,
    ) -> io::Result<Dictation> {
        self.add_entry(at, seconds, model, text, true)
    }

    fn add_entry(
        &mut self,
        at: i64,
        seconds: f32,
        model: &str,
        text: &str,
        starred: bool,
    ) -> io::Result<Dictation> {
        let item = Dictation {
            id: self.next_id,
            at,
            seconds,
            model: model.to_owned(),
            text: text.to_owned(),
            starred,
        };
        let mut line = String::new();
        if needs_leading_newline(&self.path)? {
            line.push('\n');
        }
        line.push_str(&serde_json::to_string(&item).map_err(io::Error::other)?);
        line.push('\n');
        save::append(&self.path)?.write_all(line.as_bytes())?;
        self.items.push(item.clone());
        self.next_id = self.next_id.saturating_add(1);
        Ok(item)
    }

    /// # Errors
    /// When the file cannot be rewritten; the change is then undone in memory too.
    pub fn set_starred(&mut self, id: u64, starred: bool) -> io::Result<()> {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return Ok(());
        };
        let before = item.starred;
        item.starred = starred;
        self.rewrite().inspect_err(|_| {
            if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
                item.starred = before;
            }
        })
    }

    /// Removes a dictation and returns it, so the user can undo.
    ///
    /// # Errors
    /// When the file cannot be rewritten; nothing is removed then.
    pub fn remove(&mut self, id: u64) -> io::Result<Option<Dictation>> {
        let Some(index) = self.items.iter().position(|item| item.id == id) else {
            return Ok(None);
        };
        let item = self.items.remove(index);
        match self.rewrite() {
            Ok(()) => Ok(Some(item)),
            Err(e) => {
                self.items.insert(index, item);
                Err(e)
            }
        }
    }

    /// Puts back a dictation `remove` returned.
    ///
    /// # Errors
    /// When the file cannot be rewritten.
    pub fn restore(&mut self, item: Dictation) -> io::Result<()> {
        let index = self.items.partition_point(|other| other.id < item.id);
        self.items.insert(index, item);
        self.rewrite()
    }

    /// Deletes every dictation, starred ones included, and the copies set aside
    /// when a damaged file was repaired.
    ///
    /// # Errors
    /// When a file cannot be rewritten or deleted.
    pub fn clear(&mut self) -> io::Result<()> {
        let items = std::mem::take(&mut self.items);
        if let Err(e) = self.rewrite() {
            self.items = items;
            return Err(e);
        }
        save::remove_set_aside(&self.path)
    }

    /// How many dictations [`Self::prune`] would forget.
    pub fn expiring(&self, keep: Keep, now: i64) -> usize {
        self.items
            .iter()
            .filter(|item| expired(item, keep, now))
            .count()
    }

    /// Forgets unstarred dictations older than `keep` allows; returns how many.
    ///
    /// # Errors
    /// When the file cannot be rewritten.
    pub fn prune(&mut self, keep: Keep, now: i64) -> io::Result<usize> {
        let before = self.items.len();
        let kept: Vec<Dictation> = self
            .items
            .iter()
            .filter(|item| !expired(item, keep, now))
            .cloned()
            .collect();
        let removed = before - kept.len();
        if removed > 0 {
            let old = std::mem::replace(&mut self.items, kept);
            if let Err(e) = self.rewrite() {
                self.items = old;
                return Err(e);
            }
        }
        Ok(removed)
    }

    fn rewrite(&self) -> io::Result<()> {
        let mut out = String::new();
        for item in &self.items {
            out.push_str(&serde_json::to_string(item).map_err(io::Error::other)?);
            out.push('\n');
        }
        save::replace(&self.path, out.as_bytes())
    }
}

/// Whether history should forget `item` under `keep` at time `now`.
pub fn expired(item: &Dictation, keep: Keep, now: i64) -> bool {
    !item.starred && keep.max_age().is_some_and(|age| now - item.at >= age)
}

fn needs_leading_newline(path: &std::path::Path) -> io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut byte = [0_u8; 1];
    file.read_exact(&mut byte)?;
    Ok(byte[0] != b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("yawp-history-{}-{name}.jsonl", std::process::id()))
    }

    #[test]
    fn dictations_survive_reopening_with_their_changes() -> io::Result<()> {
        let path = temp("reopen");
        let (mut history, warning) = History::open(path.clone())?;
        assert!(warning.is_none());
        let first = history.add(100, 1.5, "m", "first words")?;
        let second = history.add(200, 2.0, "m", "second words")?;
        history.set_starred(first.id, true)?;
        let removed = history.remove(second.id)?;
        assert_eq!(removed.as_ref().map(|item| item.id), Some(second.id));
        let (reopened, _) = History::open(path.clone())?;
        assert_eq!(reopened.items().len(), 1);
        assert!(reopened.items()[0].starred);
        let mut history = reopened;
        if let Some(item) = removed {
            history.restore(item)?;
        }
        assert_eq!(History::open(path.clone())?.0.items().len(), 2);
        fs::remove_file(path)
    }

    #[test]
    fn ids_are_never_reused_after_a_delete() -> io::Result<()> {
        let path = temp("ids");
        let (mut history, _) = History::open(path.clone())?;
        history.add(1, 1.0, "m", "a")?;
        let newest = history.add(2, 1.0, "m", "b")?;
        history.remove(newest.id)?;
        let next = history.add(3, 1.0, "m", "c")?;
        assert!(next.id > newest.id);
        fs::remove_file(path)
    }

    #[test]
    fn damaged_lines_are_skipped_and_the_file_kept() -> io::Result<()> {
        let path = temp("damaged");
        fs::write(
            &path,
            "{\"id\":1,\"at\":5,\"seconds\":1.0,\"model\":\"m\",\"text\":\"ok\"}\nnot json\n",
        )?;
        let (history, warning) = History::open(path.clone())?;
        assert_eq!(history.items().len(), 1);
        assert!(warning.is_some());
        let copy = path.with_extension("jsonl.damaged");
        assert!(copy.exists());
        fs::remove_file(copy)?;
        fs::remove_file(path)
    }

    #[test]
    fn a_line_cut_short_by_a_crash_does_not_swallow_the_next_dictation() -> io::Result<()> {
        let path = temp("cut");
        fs::write(
            &path,
            "{\"id\":1,\"at\":5,\"seconds\":1.0,\"model\":\"m\",\"text\":\"ok\"}\n{\"id\":2,\"at\"",
        )?;
        let (mut history, warning) = History::open(path.clone())?;
        assert!(warning.is_some());
        history.add(9, 1.0, "m", "after the crash")?;
        let (reopened, warning) = History::open(path.clone())?;
        assert!(warning.is_none());
        assert_eq!(reopened.items().len(), 2);
        assert_eq!(reopened.items()[1].text, "after the crash");
        fs::remove_file(path.with_extension("jsonl.damaged"))?;
        fs::remove_file(path)
    }

    #[test]
    fn pruning_keeps_starred_and_recent_dictations() -> io::Result<()> {
        let path = temp("prune");
        let (mut history, _) = History::open(path.clone())?;
        let day = 24 * 60 * 60;
        let old = history.add(0, 1.0, "m", "old")?;
        history.add(0, 1.0, "m", "old but starred")?;
        history.add(9 * day, 1.0, "m", "recent")?;
        history.set_starred(old.id + 1, true)?;
        // What the user is told before is what then happens.
        assert_eq!(history.expiring(Keep::Week, 10 * day), 1);
        assert_eq!(history.expiring(Keep::Forever, 10 * day), 0);
        assert_eq!(history.expiring(Keep::Nothing, 10 * day), 2);
        assert_eq!(history.prune(Keep::Week, 10 * day)?, 1);
        assert_eq!(history.items().len(), 2);
        assert_eq!(history.prune(Keep::Forever, 1000 * day)?, 0);
        assert_eq!(history.prune(Keep::Nothing, 10 * day)?, 1);
        assert_eq!(history.items()[0].text, "old but starred");
        fs::remove_file(path)
    }

    #[test]
    fn invalid_utf8_lines_are_treated_as_damaged_and_intact_lines_recovered() -> io::Result<()> {
        let path = temp("bad-utf8");
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("jsonl.damaged"));

        let mut raw = Vec::new();
        raw.extend_from_slice(
            b"{\"id\":1,\"at\":5,\"seconds\":1.0,\"model\":\"m\",\"text\":\"before\"}\n",
        );
        // Truncated 4-byte UTF-8 emoji sequence followed by a newline and an intact entry,
        // plus another truncated mid-UTF-8 line at EOF without trailing newline.
        raw.extend_from_slice(b"{\"id\":2,\"text\":\"\xF0\x9F\n");
        raw.extend_from_slice(
            b"{\"id\":3,\"at\":7,\"seconds\":1.0,\"model\":\"m\",\"text\":\"after\"}\n",
        );
        raw.extend_from_slice(b"{\"id\":4,\"text\":\"\xE2\x82");
        fs::write(&path, &raw)?;

        let (mut history, warning) = History::open(path.clone())?;
        assert!(warning.is_some());
        assert_eq!(history.items().len(), 2);
        assert_eq!(history.items()[0].text, "before");
        assert_eq!(history.items()[1].text, "after");

        let copy = path.with_extension("jsonl.damaged");
        assert!(copy.exists());
        assert_eq!(fs::read(&copy)?, raw);

        history.add_starred(9, 1.0, "m", "starred note")?;
        let (reopened, warning2) = History::open(path.clone())?;
        assert!(warning2.is_none());
        assert_eq!(reopened.items().len(), 3);
        assert!(reopened.items()[2].starred);

        fs::remove_file(copy)?;
        fs::remove_file(path)
    }

    #[test]
    fn max_u64_id_does_not_overflow_on_open_or_add() -> io::Result<()> {
        let path = temp("max-id");
        let _ = fs::remove_file(&path);
        fs::write(
            &path,
            format!(
                "{{\"id\":{},\"at\":5,\"seconds\":1.0,\"model\":\"m\",\"text\":\"max\"}}\n",
                u64::MAX
            ),
        )?;
        let (mut history, warning) = History::open(path.clone())?;
        assert!(warning.is_none());
        assert_eq!(history.items().len(), 1);
        history.add(6, 1.0, "m", "next")?;
        fs::remove_file(path)
    }

    #[test]
    fn append_after_valid_line_without_trailing_newline_preserves_both() -> io::Result<()> {
        let path = temp("no-trailing-nl");
        let _ = fs::remove_file(&path);
        fs::write(
            &path,
            r#"{"id":1,"at":5,"seconds":1.0,"model":"m","text":"first"}"#,
        )?;
        let (mut history, warning) = History::open(path.clone())?;
        assert!(warning.is_none());
        // Even if modified again without a trailing newline before add, both entries survive.
        fs::write(
            &path,
            r#"{"id":1,"at":5,"seconds":1.0,"model":"m","text":"first"}"#,
        )?;
        history.add(6, 1.0, "m", "second")?;

        let (reopened, warning2) = History::open(path.clone())?;
        assert!(warning2.is_none());
        assert_eq!(reopened.items().len(), 2);
        assert_eq!(reopened.items()[0].text, "first");
        assert_eq!(reopened.items()[1].text, "second");
        fs::remove_file(path)
    }
}
