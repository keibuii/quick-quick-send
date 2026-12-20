//! What a room allows, by the budget mode it was created in
//! (docs/design/07-limits-and-quota.md, budget modes), and the `limits`
//! object clients see.

use std::time::Duration;

use qqs_protocol::{BudgetMode, Limits};

use super::RoomConfig;

/// What a `FILE_ANNOUNCE` may ask for.
#[derive(Debug, Clone, Copy)]
pub struct FileLimits {
    pub max_file_size: u64,
    /// Files announced over the room's life.
    pub max_files: u32,
    /// Bytes announced over the room's life.
    pub max_room_upload: u64,
    pub chunk_size_min: u32,
    pub chunk_size_max: u32,
}

/// Tighter limits for rooms created in saver mode.
#[derive(Debug, Clone, Copy)]
pub struct SaverLimits {
    pub max_file_size: u64,
    pub max_receivers: u32,
    pub max_room_upload: u64,
}

impl RoomConfig {
    /// The configuration of a room created in `mode`.
    #[must_use]
    pub fn in_mode(mut self, mode: BudgetMode, saver: &SaverLimits) -> Self {
        if mode != BudgetMode::Normal {
            self.max_receivers = self.max_receivers.min(saver.max_receivers);
            self.files.max_file_size = self.files.max_file_size.min(saver.max_file_size);
            self.files.max_room_upload = self.files.max_room_upload.min(saver.max_room_upload);
        }
        self
    }

    /// `limits` for `GET /api/v1/limits`, `POST /api/v1/rooms` and `ROOM_JOINED`.
    #[must_use]
    pub fn limits(&self, mode: BudgetMode) -> Limits {
        Limits {
            mode,
            max_file_size: self.files.max_file_size,
            max_files_per_room: self.files.max_files,
            max_room_upload: self.files.max_room_upload,
            max_receivers: self.max_receivers,
            chunk_size: self.files.chunk_size_max,
            idle_ttl_seconds: whole_seconds(self.idle_ttl),
            disconnect_grace_seconds: whole_seconds(self.disconnect_grace),
        }
    }
}

/// Durations on the wire; far beyond any configured one if it does not fit.
pub(super) fn whole_seconds(duration: Duration) -> u32 {
    u32::try_from(duration.as_secs()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saver_mode_tightens_only_what_it_names() {
        let normal = RoomConfig::for_tests();
        let saver = SaverLimits {
            max_file_size: 500,
            max_receivers: 3,
            max_room_upload: 1000,
        };
        let limits = normal
            .in_mode(BudgetMode::Saver, &saver)
            .limits(BudgetMode::Saver);
        assert_eq!(
            (
                limits.max_file_size,
                limits.max_receivers,
                limits.max_room_upload
            ),
            (500, 3, 1000)
        );
        assert_eq!(limits.max_files_per_room, normal.files.max_files);
        let same = normal.in_mode(BudgetMode::Normal, &saver);
        assert_eq!(same.max_receivers, normal.max_receivers);
    }
}
