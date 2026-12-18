//! Config files on top of each other: the defaults, then what one server changes.

use std::path::Path;

use toml::{Table, Value};

use super::ConfigError;

pub(super) fn read(path: &Path) -> Result<Table, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_owned(),
        source,
    })?;
    text.parse().map_err(|source| ConfigError::Syntax {
        path: path.to_owned(),
        source,
    })
}

/// Sections are merged key by key; every other value is replaced.
pub(super) fn merge(base: &mut Table, over: Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Table(section)), Value::Table(changes)) => merge(section, changes),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_files_override_single_keys() {
        let mut table: Table = "[room]\na = 1\nb = 1\n[room.x]\nc = 1\n[other]\nd = 1"
            .parse()
            .expect("base");
        let over = "[room]\nb = 2\n[room.x]\nc = 2\n[other]\n"
            .parse()
            .expect("override");
        merge(&mut table, over);
        let expected: Table = "[room]\na = 1\nb = 2\n[room.x]\nc = 2\n[other]\nd = 1"
            .parse()
            .expect("expected");
        assert_eq!(table, expected);
    }
}
