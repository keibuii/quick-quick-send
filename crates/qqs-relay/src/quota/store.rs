//! The budget counters on disk (`<state_dir>/budget.json`), so a restart
//! does not forget today's or this cycle's egress.

use std::io;
use std::path::Path;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub(super) day: Date,
    pub(super) daily_egress: u64,
    pub(super) cycle: Date,
    pub(super) monthly_egress: u64,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum StoreError {
    #[error("budget file: {0}")]
    Io(#[from] io::Error),
    #[error("budget file: {0}")]
    Json(#[from] serde_json::Error),
}

/// `None` when nothing was saved yet.
pub(super) fn load(path: &Path) -> Result<Option<Snapshot>, StoreError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Writes a temporary file and renames it, so a crash never leaves half a file.
pub(super) fn save(path: &Path, snapshot: &Snapshot) -> Result<(), StoreError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(snapshot)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn saved_snapshot_loads_back() {
        let dir = std::env::temp_dir().join(format!("qqs-budget-{}", std::process::id()));
        let path = dir.join("budget.json");
        assert!(load(&path).expect("missing is fine").is_none());
        let snapshot = Snapshot {
            day: date(2026, 12, 18),
            daily_egress: 7,
            cycle: date(2026, 12, 1),
            monthly_egress: 70,
        };
        save(&path, &snapshot).expect("save");
        assert_eq!(load(&path).expect("load"), Some(snapshot));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
