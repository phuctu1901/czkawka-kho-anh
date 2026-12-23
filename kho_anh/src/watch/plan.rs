//! Decisions of the watcher that need no disk or database: how to catch up with a root, and what one event
//! means for the index.

use std::path::{Path, PathBuf};

use super::fsevents::{Event, flag};
use crate::{db::WatchRoot, model::CatchUp, scan};

const DAY_SECONDS: i64 = 24 * 60 * 60;

/// How to learn what changed in a root while nobody was watching it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Ask the system for every event after this id.
    Replay(u64),
    /// Compare the whole root with the index.
    FullScan(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The root was never watched to the end of a full scan.
    NoSavedPosition,
    /// The volume keeps no event history (or it is hidden from the system).
    NoHistory,
    /// The history was restarted: the volume was unplugged, used elsewhere, or its journal was thrown away.
    HistoryChanged,
    /// The saved id is ahead of the system's counter.
    IdsRestarted,
    /// The periodic safety net is due.
    SafetyNet,
}

impl Start {
    pub const fn catch_up(self) -> CatchUp {
        match self {
            Self::Replay(_) => CatchUp::Replay,
            Self::FullScan(_) => CatchUp::FullScan,
        }
    }
}

/// Replay is trusted only when the same history that produced the saved id is still there and a full scan is
/// not due anyway.
pub fn start(
    saved: Option<&WatchRoot>,
    volume_uuid: Option<&str>,
    current_event_id: u64,
    now: i64,
    full_scan_days: u32,
) -> Start {
    let Some(volume_uuid) = volume_uuid else {
        return Start::FullScan(Reason::NoHistory);
    };
    let Some((saved_uuid, event_id, full_scan_at)) =
        saved.and_then(|saved| Some((saved.volume_uuid.as_deref()?, saved.event_id?, saved.full_scan_at?)))
    else {
        return Start::FullScan(Reason::NoSavedPosition);
    };
    if saved_uuid != volume_uuid {
        Start::FullScan(Reason::HistoryChanged)
    } else if event_id > current_event_id {
        Start::FullScan(Reason::IdsRestarted)
    } else if full_scan_due(Some(full_scan_at), now, full_scan_days) {
        Start::FullScan(Reason::SafetyNet)
    } else {
        Start::Replay(event_id)
    }
}

pub fn full_scan_due(full_scan_at: Option<i64>, now: i64, full_scan_days: u32) -> bool {
    full_scan_at.is_none_or(|at| now.saturating_sub(at) >= i64::from(full_scan_days) * DAY_SECONDS || at > now)
}

/// What one event asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Compare this file with its row.
    File(PathBuf),
    /// Compare everything under this folder with the index.
    Dir(PathBuf),
    /// Events were lost for the whole root, or the root itself was replaced.
    FullScan,
    /// The root itself moved, was mounted or unmounted: check that it is still there.
    CheckRoot,
    /// Every event from before the stream started has been delivered.
    HistoryDone,
    Ignore,
}

/// `root` is the library folder as configured, `real_root` the same folder with symlinks resolved, which is
/// how the system reports paths.
pub fn classify(root: &Path, real_root: &Path, event: &Event) -> Action {
    let flags = event.flags;
    if flags & flag::IDS_WRAPPED != 0 {
        return Action::FullScan;
    }
    if flags & flag::HISTORY_DONE != 0 {
        return Action::HistoryDone;
    }
    if flags & (flag::ROOT_CHANGED | flag::MOUNT | flag::UNMOUNT) != 0 {
        return Action::CheckRoot;
    }
    let Ok(inside) = event.path.strip_prefix(real_root) else {
        return Action::Ignore;
    };
    let path = root.join(inside);
    let is_root = inside.as_os_str().is_empty();
    if flags & flag::MUST_SCAN_SUBDIRS != 0 {
        return if is_root {
            Action::FullScan
        } else if scan::is_visible(root, &path) {
            Action::Dir(path)
        } else {
            Action::Ignore
        };
    }
    let moved = flags & (flag::CREATED | flag::REMOVED | flag::RENAMED) != 0;
    if is_root {
        // The root was moved away and back: what happened to it elsewhere is in nobody's history of this path.
        // "Created" is not a sign of that: the system repeats it on later events of a folder made recently.
        let replaced = flags & (flag::REMOVED | flag::RENAMED) != 0;
        return if replaced { Action::FullScan } else { Action::Ignore };
    }
    if !scan::is_visible(root, &path) || flags & flag::IS_SYMLINK != 0 {
        return Action::Ignore;
    }
    if flags & flag::IS_DIR != 0 {
        // Files created inside report themselves; a folder moved in or out reports only itself.
        return if moved { Action::Dir(path) } else { Action::Ignore };
    }
    if flags & flag::IS_FILE != 0 {
        let content = flags & (flag::MODIFIED | flag::INODE_META) != 0;
        return if (moved || content) && scan::kind_of(&path).is_some() {
            Action::File(path)
        } else {
            Action::Ignore
        };
    }
    // History of a volume without file-level detail names only the folder that changed.
    Action::Dir(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(uuid: &str, event_id: u64, full_scan_at: i64) -> WatchRoot {
        WatchRoot {
            volume_uuid: Some(uuid.to_string()),
            event_id: Some(event_id),
            full_scan_at: Some(full_scan_at),
        }
    }

    #[test]
    fn replay_needs_the_same_history_a_saved_id_and_a_recent_full_scan() {
        let now = 100 * DAY_SECONDS;
        let recent = now - DAY_SECONDS;
        let good = saved("A", 500, recent);
        assert_eq!(start(Some(&good), Some("A"), 900, now, 7), Start::Replay(500));
        assert_eq!(
            start(None, Some("A"), 900, now, 7),
            Start::FullScan(Reason::NoSavedPosition)
        );
        assert_eq!(
            start(Some(&good), None, 900, now, 7),
            Start::FullScan(Reason::NoHistory)
        );
        // exFAT gets a new history id at every mount.
        assert_eq!(
            start(Some(&good), Some("B"), 900, now, 7),
            Start::FullScan(Reason::HistoryChanged)
        );
        assert_eq!(
            start(Some(&good), Some("A"), 400, now, 7),
            Start::FullScan(Reason::IdsRestarted)
        );
        let stale = saved("A", 500, now - 7 * DAY_SECONDS);
        assert_eq!(
            start(Some(&stale), Some("A"), 900, now, 7),
            Start::FullScan(Reason::SafetyNet)
        );
        assert_eq!(start(Some(&stale), Some("A"), 900, now, 8), Start::Replay(500));
        let never_scanned = WatchRoot {
            full_scan_at: None,
            ..good
        };
        assert_eq!(
            start(Some(&never_scanned), Some("A"), 900, now, 7),
            Start::FullScan(Reason::NoSavedPosition)
        );
        assert_eq!(Start::Replay(1).catch_up(), CatchUp::Replay);
        assert_eq!(Start::FullScan(Reason::SafetyNet).catch_up(), CatchUp::FullScan);
    }

    #[test]
    fn a_full_scan_is_due_after_the_interval_or_when_the_clock_went_back() {
        assert!(full_scan_due(None, 10, 7));
        assert!(!full_scan_due(Some(0), 7 * DAY_SECONDS - 1, 7));
        assert!(full_scan_due(Some(0), 7 * DAY_SECONDS, 7));
        assert!(full_scan_due(Some(50), 10, 7));
    }

    fn event(path: &str, flags: u32) -> Event {
        Event {
            path: PathBuf::from(path),
            flags,
            id: 1,
        }
    }

    #[test]
    fn events_are_mapped_to_the_configured_root_and_filtered() {
        let root = Path::new("/tmp/lib");
        let real = Path::new("/private/tmp/lib");
        let act = |path: &str, flags: u32| classify(root, real, &event(path, flags));
        let file = flag::IS_FILE;
        let dir = flag::IS_DIR;
        assert_eq!(
            act("/private/tmp/lib/2024/a.jpg", file | flag::CREATED),
            Action::File("/tmp/lib/2024/a.jpg".into())
        );
        assert_eq!(
            act("/private/tmp/lib/a.JPG", file | flag::RENAMED),
            Action::File("/tmp/lib/a.JPG".into())
        );
        assert_eq!(
            act("/private/tmp/lib/a.jpg", file | flag::INODE_META),
            Action::File("/tmp/lib/a.jpg".into())
        );
        // Not media, hidden, the app's work folders, attribute-only changes, other folders.
        assert_eq!(act("/private/tmp/lib/notes.txt", file | flag::CREATED), Action::Ignore);
        assert_eq!(
            act("/private/tmp/lib/.hidden/a.jpg", file | flag::CREATED),
            Action::Ignore
        );
        assert_eq!(
            act("/private/tmp/lib/2024/._a.jpg", file | flag::CREATED),
            Action::Ignore
        );
        assert_eq!(
            act("/private/tmp/lib/.kho-anh-import/x/a.jpg", file | flag::CREATED),
            Action::Ignore
        );
        assert_eq!(
            act(
                "/private/tmp/lib/.photo-organizer/journal-1.jsonl",
                file | flag::MODIFIED
            ),
            Action::Ignore
        );
        assert_eq!(
            act("/private/tmp/lib/.kho-anh-restore/a.jpg", file | flag::RENAMED),
            Action::Ignore
        );
        assert_eq!(act("/private/tmp/lib/a.jpg", file | 0x8000), Action::Ignore);
        assert_eq!(act("/private/tmp/other/a.jpg", file | flag::CREATED), Action::Ignore);
        assert_eq!(
            act("/private/tmp/lib/link.jpg", flag::IS_SYMLINK | flag::CREATED),
            Action::Ignore
        );
        // Folders: only when they appear, vanish or move.
        assert_eq!(
            act("/private/tmp/lib/trip", dir | flag::RENAMED),
            Action::Dir("/tmp/lib/trip".into())
        );
        assert_eq!(act("/private/tmp/lib/trip", dir | flag::INODE_META), Action::Ignore);
        assert_eq!(act("/private/tmp/lib/trip", 0), Action::Dir("/tmp/lib/trip".into()));
        // Gaps.
        assert_eq!(
            act("/private/tmp/lib/trip", flag::MUST_SCAN_SUBDIRS),
            Action::Dir("/tmp/lib/trip".into())
        );
        assert_eq!(act("/private/tmp/lib", flag::MUST_SCAN_SUBDIRS | 0x2), Action::FullScan);
        assert_eq!(act("/private/tmp/lib", flag::IDS_WRAPPED), Action::FullScan);
        assert_eq!(act("/private/tmp/lib", dir | flag::RENAMED), Action::FullScan);
        assert_eq!(
            act("/private/tmp/lib", dir | flag::INODE_META | flag::CREATED),
            Action::Ignore
        );
        assert_eq!(act("/private/tmp/lib", flag::ROOT_CHANGED), Action::CheckRoot);
        assert_eq!(act("/private/tmp/lib", flag::UNMOUNT), Action::CheckRoot);
        assert_eq!(act("/private/tmp/lib", flag::HISTORY_DONE), Action::HistoryDone);
    }
}
