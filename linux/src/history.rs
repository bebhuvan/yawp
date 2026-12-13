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
        for line in io::BufReader::new(file).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Dictation>(&line) {
                Ok(item) => items.push(item),
                Err(_) => damaged += 1,
            }
        }
        items.sort_by_key(|item| item.id);
        let next_id = items.last().map_or(1, |last| last.id + 1);
        let history = Self {
            path,
            items,
            next_id,
        };
        if damaged == 0 {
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
        let item = Dictation {
            id: self.next_id,
            at,
            seconds,
            model: model.to_owned(),
            text: text.to_owned(),
            starred: false,
        };
        let mut line = serde_json::to_string(&item).map_err(io::Error::other)?;
        line.push('\n');
        save::append(&self.path)?.write_all(line.as_bytes())?;
        self.items.push(item.clone());
        self.next_id += 1;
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

    /// Deletes every dictation, starred ones included.
    ///
    /// # Errors
    /// When the file cannot be rewritten.
    pub fn clear(&mut self) -> io::Result<()> {
        let items = std::mem::take(&mut self.items);
        let result = self.rewrite();
        if result.is_err() {
            self.items = items;
        }
        result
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
        assert_eq!(history.prune(Keep::Week, 10 * day)?, 1);
        assert_eq!(history.items().len(), 2);
        assert_eq!(history.prune(Keep::Forever, 1000 * day)?, 0);
        assert_eq!(history.prune(Keep::Nothing, 10 * day)?, 1);
        assert_eq!(history.items()[0].text, "old but starred");
        fs::remove_file(path)
    }
}
