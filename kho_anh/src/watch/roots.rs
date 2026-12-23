//! Which roots the watcher follows: starting and ending their streams as drives come and go, and getting a
//! root compared in full when events alone cannot be trusted.

use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

use super::{
    Msg,
    debounce::Debounce,
    fsevents::{self, Event, SINCE_NOW, Stream},
    lock,
    plan::{self, Start},
    service::{Need, Service, Watched, unix_now},
};
use crate::{model::CatchUp, scan};

impl Service {
    /// Starts watching roots that became reachable and lets go of roots that were unplugged or removed.
    pub(super) fn sync_roots(&mut self) {
        let roots = match self.library.db.roots() {
            Ok(roots) => roots,
            Err(e) => {
                log::error!("Cannot read the library folders: {e}");
                return;
            }
        };
        let mut kept = Vec::with_capacity(self.watched.len());
        for watched in std::mem::take(&mut self.watched) {
            let configured = roots.contains(&watched.root);
            let there = std::fs::metadata(&watched.root_path).is_ok_and(|m| m.is_dir() && m.dev() == watched.device);
            if configured && there {
                kept.push(watched);
                continue;
            }
            log::info!("No longer watching {}", watched.root);
            self.save_position(&watched);
        }
        self.watched = kept;
        for root in &roots {
            if self.watched.iter().any(|w| &w.root == root) {
                continue;
            }
            if Path::new(root).is_dir() {
                self.marked_offline.remove(root);
                self.start_watching(root);
            } else if self.marked_offline.insert(root.clone()) {
                // An unplugged drive keeps its rows; they only show as offline.
                match scan::mark_root_offline(&self.library.db, root) {
                    Ok(rows) => log::info!("{root} is not reachable, {rows} photos marked offline"),
                    Err(e) => log::error!("Cannot mark {root} offline: {e}"),
                }
            }
        }
    }

    fn start_watching(&mut self, root: &str) {
        let root_path = PathBuf::from(root);
        let (Ok(real_root), Ok(metadata)) = (std::fs::canonicalize(&root_path), std::fs::metadata(&root_path)) else {
            return;
        };
        let uuid = fsevents::volume_uuid(&real_root);
        let saved = self.library.db.watch_root(root).unwrap_or_default();
        let days = self
            .library
            .db
            .full_scan_interval_days()
            .unwrap_or(crate::db::DEFAULT_FULL_SCAN_DAYS);
        let current = fsevents::current_event_id();
        let decision = plan::start(saved.as_ref(), uuid.as_deref(), current, unix_now(), days);
        let (since, baseline) = match decision {
            Start::Replay(id) => (id, id),
            Start::FullScan(_) => (SINCE_NOW, current),
        };
        self.generation += 1;
        let Some(stream) = self.open_stream(root, &real_root, since) else {
            log::warn!("Cannot watch {root}; it will be tried again");
            return;
        };
        log::info!("Watching {root}: {decision:?}, volume history {uuid:?}");
        if matches!(decision, Start::Replay(_))
            && let Err(e) = scan::mark_root_online(&self.library.db, root)
        {
            log::error!("Cannot mark {root} online: {e}");
        }
        self.watched.push(Watched {
            root: root.to_string(),
            root_path,
            real_root,
            device: metadata.dev(),
            generation: self.generation,
            stream,
            uuid,
            seen_id: baseline,
            saved_id: None,
            phase: decision.catch_up(),
            history_done: false,
            scan_needed: matches!(decision, Start::FullScan(_)).then_some(Need {
                since: baseline,
                replayable: true,
            }),
            debounce: Debounce::new(Duration::from_millis(self.watch().settle_ms.load(Ordering::Acquire))),
        });
    }

    fn open_stream(&self, root: &str, real_root: &Path, since: u64) -> Option<Stream> {
        let sender = self.sender.clone();
        let root = root.to_string();
        let generation = self.generation;
        let ignore_self = self.watch().ignore_self.load(Ordering::Acquire);
        Stream::start(real_root, since, ignore_self, move |events: Vec<Event>| {
            // The watcher has stopped when this fails; the events are replayed at the next start.
            let _ = sender.send(Msg::Events {
                root: root.clone(),
                generation,
                events,
            });
        })
    }

    /// A root whose last full comparison is older than the configured interval gets one.
    pub(super) fn check_safety_net(&mut self) {
        let days = self
            .library
            .db
            .full_scan_interval_days()
            .unwrap_or(crate::db::DEFAULT_FULL_SCAN_DAYS);
        let now = unix_now();
        for watched in &mut self.watched {
            if watched.scan_needed.is_some() {
                continue;
            }
            let scanned_at = self
                .library
                .db
                .watch_root(&watched.root)
                .ok()
                .flatten()
                .and_then(|w| w.full_scan_at);
            if plan::full_scan_due(scanned_at, now, days) {
                log::info!("{} was not compared in full for {days} days", watched.root);
                watched.scan_needed = Some(Need {
                    since: fsevents::current_event_id(),
                    replayable: false,
                });
                watched.phase = CatchUp::FullScan;
            }
        }
    }

    pub(super) fn accept_scans(&mut self) {
        let finished = std::mem::take(&mut *lock(&self.watch().finished));
        for done in finished {
            for index in 0..self.watched.len() {
                let Some(watched) = self.watched.get(index) else {
                    continue;
                };
                let Some(need) = watched.scan_needed else { continue };
                if !done.walked.contains(&watched.root) {
                    continue;
                }
                // The scan began before this root was watched: replay what happened in between.
                let replay = done.event_id < need.since;
                if replay && !(need.replayable && watched.uuid.is_some()) {
                    continue;
                }
                let stream = if replay {
                    let (root, real_root) = (watched.root.clone(), watched.real_root.clone());
                    self.generation += 1;
                    let Some(stream) = self.open_stream(&root, &real_root, done.event_id) else {
                        continue;
                    };
                    Some(stream)
                } else {
                    None
                };
                let generation = self.generation;
                let Some(watched) = self.watched.get_mut(index) else {
                    continue;
                };
                watched.scan_needed = None;
                watched.phase = CatchUp::None;
                if let Some(stream) = stream {
                    watched.stream = stream;
                    watched.generation = generation;
                    watched.seen_id = done.event_id;
                    watched.history_done = false;
                    watched.phase = CatchUp::Replay;
                }
            }
        }
    }

    pub(super) fn request_scans(&self) {
        let roots: Vec<String> = self
            .watched
            .iter()
            .filter(|w| w.scan_needed.is_some())
            .map(|w| w.root.clone())
            .collect();
        // Refused while a scan or an import holds the slot; asked again at the next tick.
        if !roots.is_empty() {
            self.library.start_scan(Some(roots));
        }
    }
}
