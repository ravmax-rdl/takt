//! The reminders already shown, kept in a small JSON file next to the cache
//! (not in the synced event tables) so a restart does not show them again.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

/// Reminder key -> when it was due (Unix seconds).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    fired: BTreeMap<String, i64>,
    #[serde(skip)]
    dirty: bool,
}

impl Ledger {
    /// Reads the file. A missing or unreadable file gives an empty ledger: at
    /// worst a reminder due within the grace period shows once more.
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                tracing::warn!(%error, "ignoring an unreadable reminder ledger");
                Self::default()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::warn!(%error, "cannot read the reminder ledger");
                Self::default()
            }
        }
    }

    /// Writes the file through a temporary one, so a crash leaves the old or
    /// the new content, never half of it.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)?;
        self.dirty = false;
        Ok(())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.fired.contains_key(key)
    }

    pub fn insert(&mut self, key: &str, due: DateTime<Utc>) {
        self.fired.insert(key.to_owned(), due.timestamp());
        self.dirty = true;
    }

    /// Forgets what was due before `now - keep`. Anything that old is past the
    /// grace period anyway and is never shown, so forgetting it is safe.
    pub fn prune(&mut self, now: DateTime<Utc>, keep: TimeDelta) {
        let oldest = (now - keep).timestamp();
        let before = self.fired.len();
        self.fired.retain(|_, due| *due >= oldest);
        self.dirty |= self.fired.len() != before;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn len(&self) -> usize {
        self.fired.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fired.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 23, 10, minute, 0).unwrap()
    }

    #[test]
    fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reminders.json");
        let mut ledger = Ledger::load(&path);
        assert!(ledger.is_empty());
        ledger.insert("a", at(0));
        assert!(ledger.is_dirty());
        ledger.save(&path).unwrap();
        assert!(!ledger.is_dirty());
        let again = Ledger::load(&path);
        assert!(again.contains("a"));
        assert!(!again.contains("b"));
    }

    #[test]
    fn a_damaged_file_gives_an_empty_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reminders.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(Ledger::load(&path).is_empty());
    }

    #[test]
    fn prune_forgets_only_the_old() {
        let mut ledger = Ledger::default();
        ledger.insert("old", at(0));
        ledger.insert("new", at(50));
        ledger.prune(at(59), TimeDelta::minutes(30));
        assert!(!ledger.contains("old"));
        assert!(ledger.contains("new"));
        assert!(ledger.is_dirty());
    }
}
