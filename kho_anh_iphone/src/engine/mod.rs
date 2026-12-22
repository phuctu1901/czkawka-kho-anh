//! The import run: download each new file into a work folder, verify and hash it, drop exact duplicates, then
//! journal it and move it into `<destination>/<YYYY>/<MM>/` without ever replacing a file. Nothing is written
//! to the device.

mod place;
mod report;
mod workspace;

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

use chrono::{Local, NaiveDateTime};
use log::warn;

use self::{
    place::{Candidate, Slot, assign_names},
    report::Reporter,
    workspace::Workspace,
};
use crate::{
    DeviceItem, Failure, ImportStage, ImportStatus, ItemKind, LibraryIndex, PhoneDevice, PhoneError, PhoneSource,
    dates::{dated_folder, exif_capture_date, format_taken_at, to_system_time},
    fsutil,
    journal::{ImportedFile, Journal},
    plan::{DetailedPlan, FREE_SPACE_RESERVE, plan_import},
};

#[derive(Clone, Debug, Default)]
pub struct ImportOptions {
    /// Also import `.AAE`/`.XMP` companions next to their photo. Off by default: the viewer has no use for them.
    pub include_sidecars: bool,
    /// Download here first (a folder on the internal disk) and copy to the destination afterwards. `None`
    /// downloads straight into the work folder inside the destination.
    pub staging_dir: Option<PathBuf>,
    /// Stop after about this many new files; a group is never split.
    pub limit: Option<usize>,
}

/// A file the run moved into the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedFile {
    pub path: PathBuf,
    pub record: ImportedFile,
}

#[derive(Clone, Debug, Default)]
pub struct ImportOutcome {
    /// Id of the journal, `None` when nothing had to be placed.
    pub import_id: Option<u64>,
    pub placed: Vec<PlacedFile>,
    /// Device files skipped because the library has them, whether known before or found after the download.
    pub already_in_library: usize,
    pub errors: Vec<Failure>,
    pub cancelled: bool,
}

pub struct Importer<'a> {
    source: &'a dyn PhoneSource,
    index: &'a dyn LibraryIndex,
    options: ImportOptions,
    free_space: fn(&Path) -> io::Result<u64>,
}

struct WorkGroup {
    taken_at: Option<NaiveDateTime>,
    items: Vec<DeviceItem>,
}

/// A downloaded, verified file waiting in the work folder.
struct Fetched {
    item: DeviceItem,
    path: PathBuf,
    blake3: String,
}

impl<'a> Importer<'a> {
    pub fn new(source: &'a dyn PhoneSource, index: &'a dyn LibraryIndex) -> Self {
        Self {
            source,
            index,
            options: ImportOptions::default(),
            free_space: fsutil::available_bytes,
        }
    }

    #[must_use]
    pub fn with_options(mut self, options: ImportOptions) -> Self {
        self.options = options;
        self
    }

    /// Replaces how free space of the destination is measured.
    #[must_use]
    pub fn with_free_space_probe(mut self, probe: fn(&Path) -> io::Result<u64>) -> Self {
        self.free_space = probe;
        self
    }

    fn device(&self, device_id: &str) -> Result<PhoneDevice, PhoneError> {
        self.source
            .devices()?
            .into_iter()
            .find(|device| device.id == device_id)
            .ok_or_else(|| PhoneError::DeviceNotFound(device_id.to_string()))
    }

    /// Lists the device and decides what is new. Blocks while the device enumerates; writes nothing.
    pub fn plan(&self, device_id: &str, destination: &Path, cancel: &AtomicBool) -> Result<DetailedPlan, PhoneError> {
        self.device(device_id)?;
        let items = self.source.list_items(device_id, cancel)?;
        let free_bytes = (self.free_space)(destination).map_err(|e| PhoneError::io(destination, e))?;
        plan_import(
            device_id,
            items,
            self.index,
            destination,
            free_bytes,
            self.options.include_sidecars,
        )
    }

    /// Imports everything new. `on_status` is called on this thread for every change. Fails before touching the
    /// destination when the device is unusable or space is short; failures of single files are collected in
    /// the outcome instead.
    pub fn run(
        &self,
        device_id: &str,
        destination: &Path,
        cancel: &AtomicBool,
        on_status: &mut dyn FnMut(&ImportStatus),
    ) -> Result<ImportOutcome, PhoneError> {
        let mut reporter = Reporter::start(on_status);
        let result = self.run_reported(device_id, destination, cancel, &mut reporter);
        let import_id = result.as_ref().ok().and_then(|outcome| outcome.import_id);
        let status = reporter.finish(import_id);
        result.map(|mut outcome| {
            outcome.errors = status.errors;
            outcome
        })
    }

    fn run_reported(
        &self,
        device_id: &str,
        destination: &Path,
        cancel: &AtomicBool,
        reporter: &mut Reporter<'_>,
    ) -> Result<ImportOutcome, PhoneError> {
        let device = self.device(device_id)?;
        let plan = self.plan(device_id, destination, cancel)?;
        let groups = self.work_groups(&plan);
        let outcome = ImportOutcome {
            already_in_library: plan.summary.already_in_library,
            ..ImportOutcome::default()
        };
        if groups.is_empty() {
            return Ok(outcome);
        }
        let items = groups.iter().map(|group| group.items.len()).sum();
        let bytes: u64 = groups.iter().flat_map(|group| &group.items).map(|item| item.size).sum();
        let needed = bytes.saturating_add(FREE_SPACE_RESERVE);
        if plan.summary.free_bytes < needed {
            return Err(PhoneError::InsufficientSpace {
                destination: destination.to_path_buf(),
                needed,
                free: plan.summary.free_bytes,
            });
        }

        let workspace = Workspace::create(destination, self.options.staging_dir.as_deref())?;
        reporter.set_totals(items, bytes);
        let mut run = Run {
            importer: self,
            device,
            destination,
            cancel,
            reporter,
            workspace,
            started_at: format_taken_at(Local::now().naive_local()),
            journal: None,
            seen_hashes: HashSet::new(),
            outcome,
        };
        let ended = run.import_groups(&groups);
        run.workspace.remove();
        match ended {
            Ok(()) => {}
            Err(PhoneError::Cancelled) => run.outcome.cancelled = true,
            Err(e) => run.reporter.error(Failure::new(None, &e)),
        }
        Ok(run.outcome)
    }

    /// The new files of the plan, cut at a group boundary once the limit is reached.
    fn work_groups(&self, plan: &DetailedPlan) -> Vec<WorkGroup> {
        let limit = self.options.limit.unwrap_or(usize::MAX);
        let mut taken = 0;
        plan.groups
            .iter()
            .filter_map(|group| {
                let items: Vec<DeviceItem> = group.new_members().cloned().collect();
                (!items.is_empty()).then_some(WorkGroup {
                    taken_at: group.taken_at,
                    items,
                })
            })
            .take_while(|group| {
                let room = taken < limit;
                taken += group.items.len();
                room
            })
            .collect()
    }
}

struct Run<'a, 'r> {
    importer: &'a Importer<'a>,
    device: PhoneDevice,
    destination: &'a Path,
    cancel: &'a AtomicBool,
    reporter: &'a mut Reporter<'r>,
    workspace: Workspace,
    started_at: String,
    journal: Option<Journal>,
    /// Content placed by this run, so a file the device lists twice is placed once.
    seen_hashes: HashSet<String>,
    outcome: ImportOutcome,
}

fn remove_quietly(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        warn!("Cannot remove temporary file {path:?}: {e}");
    }
}

impl Run<'_, '_> {
    /// `Err` ends the run: cancelled, the device is gone, or the journal cannot be written.
    fn import_groups(&mut self, groups: &[WorkGroup]) -> Result<(), PhoneError> {
        for group in groups {
            let fetched = self.fetch_group(group)?;
            self.place_group(group, fetched)?;
        }
        Ok(())
    }

    fn fetch_group(&mut self, group: &WorkGroup) -> Result<Vec<Fetched>, PhoneError> {
        let mut fetched = Vec::with_capacity(group.items.len());
        for item in &group.items {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(PhoneError::Cancelled);
            }
            match self.fetch(item) {
                Ok(Some(file)) => fetched.push(file),
                Ok(None) => {
                    self.outcome.already_in_library += 1;
                    self.reporter.item_done(item.size);
                }
                Err(e) if matches!(e, PhoneError::Cancelled) || e.ends_run() => return Err(e),
                Err(e) => {
                    self.reporter.error(Failure::new(Some(&item.name), &e));
                    self.reporter.item_done(item.size);
                }
            }
        }
        Ok(fetched)
    }

    /// Downloads and checks one file; `None` when the library already holds its content.
    fn fetch(&mut self, item: &DeviceItem) -> Result<Option<Fetched>, PhoneError> {
        self.reporter.stage(ImportStage::Copying);
        let reporter = &mut *self.reporter;
        let downloaded = self.importer.source.download(
            &self.device.id,
            item,
            &self.workspace.download_dir,
            self.cancel,
            &mut |bytes| reporter.partial(bytes),
        )?;
        self.reporter.stage(ImportStage::Verifying);
        let verified = self.verify(item, &downloaded);
        if !matches!(&verified, Ok(Some(file)) if file.path == downloaded) {
            remove_quietly(&downloaded);
        }
        verified
    }

    fn verify(&self, item: &DeviceItem, downloaded: &Path) -> Result<Option<Fetched>, PhoneError> {
        let (blake3, size) = fsutil::hash_file(downloaded).map_err(|e| PhoneError::io(downloaded, e))?;
        if size != item.size {
            return Err(PhoneError::SizeMismatch {
                name: item.name.clone(),
                expected: item.size,
                received: size,
            });
        }
        if self.importer.index.has_hash(&blake3) || self.seen_hashes.contains(&blake3) {
            return Ok(None);
        }
        let path = if self.workspace.is_staged() {
            self.copy_to_work_dir(item, downloaded, &blake3)?
        } else {
            downloaded.to_path_buf()
        };
        Ok(Some(Fetched {
            item: item.clone(),
            path,
            blake3,
        }))
    }

    /// Brings a staged download onto the destination volume and checks the copy.
    fn copy_to_work_dir(&self, item: &DeviceItem, staged: &Path, blake3: &str) -> Result<PathBuf, PhoneError> {
        let copy = self.workspace.work_dir.join(&item.name);
        fs::copy(staged, &copy).map_err(|e| PhoneError::io(&copy, e))?;
        if !fsutil::has_content(&copy, item.size, blake3) {
            remove_quietly(&copy);
            return Err(PhoneError::CopyMismatch {
                name: item.name.clone(),
            });
        }
        Ok(copy)
    }

    fn fail_all(&mut self, files: &[Fetched], reason: &PhoneError) {
        for file in files {
            self.reporter.error(Failure::new(Some(&file.item.name), reason));
            self.reporter.item_done(file.item.size);
            remove_quietly(&file.path);
        }
    }

    fn place_group(&mut self, group: &WorkGroup, fetched: Vec<Fetched>) -> Result<(), PhoneError> {
        if fetched.is_empty() {
            return Ok(());
        }
        let taken_at = fetched
            .iter()
            .filter(|file| file.item.kind == ItemKind::Image)
            .find_map(|file| exif_capture_date(&file.path))
            .or(group.taken_at);
        let relative_folder = dated_folder(taken_at);
        let folder = self.destination.join(&relative_folder);
        if let Err(source) = fs::create_dir_all(&folder) {
            self.fail_all(&fetched, &PhoneError::CreateFolder { path: folder, source });
            return Ok(());
        }
        let candidates: Vec<Candidate<'_>> = fetched
            .iter()
            .map(|file| Candidate {
                name: &file.item.name,
                size: file.item.size,
                blake3: &file.blake3,
            })
            .collect();
        let Some(slots) = assign_names(&folder, &candidates) else {
            self.fail_all(&fetched, &PhoneError::NoFreeName(folder));
            return Ok(());
        };

        let modified = taken_at.and_then(to_system_time);
        for (file, slot) in fetched.into_iter().zip(slots) {
            match slot {
                Slot::Identical(_) => {
                    self.outcome.already_in_library += 1;
                    remove_quietly(&file.path);
                }
                Slot::Free(name) => {
                    let record = ImportedFile {
                        path: format!("{}/{name}", relative_folder.to_string_lossy()),
                        name: file.item.name.clone(),
                        size: file.item.size,
                        blake3: file.blake3.clone(),
                        taken_at: taken_at.map(format_taken_at),
                        device_folder: file.item.folder.clone(),
                        device_created: file.item.created,
                    };
                    self.place_file(&file, record, &folder.join(&name), modified)?;
                }
            }
            self.reporter.item_done(file.item.size);
        }
        Ok(())
    }

    /// Journals first, then moves: a crash in between leaves a journal line without a file, which undo and
    /// resume both ignore, never a file without a journal line.
    fn place_file(
        &mut self,
        file: &Fetched,
        record: ImportedFile,
        target: &Path,
        modified: Option<SystemTime>,
    ) -> Result<(), PhoneError> {
        self.journal()?.append(&record)?;
        let moved =
            fsutil::finish_file(&file.path, modified).and_then(|()| fsutil::rename_no_replace(&file.path, target));
        match moved {
            Ok(()) => {
                self.seen_hashes.insert(record.blake3.clone());
                self.outcome.placed.push(PlacedFile {
                    path: target.to_path_buf(),
                    record,
                });
            }
            Err(source) => {
                let error = PhoneError::Place {
                    target: target.to_path_buf(),
                    source,
                };
                self.reporter.error(Failure::new(Some(&record.name), &error));
                remove_quietly(&file.path);
            }
        }
        Ok(())
    }

    fn journal(&mut self) -> Result<&mut Journal, PhoneError> {
        if self.journal.is_none() {
            let journal = Journal::create(
                self.destination,
                self.workspace.import_id,
                &self.device.id,
                &self.device.name,
                self.started_at.clone(),
            )?;
            self.outcome.import_id = Some(self.workspace.import_id);
            self.journal = Some(journal);
        }
        self.journal
            .as_mut()
            .ok_or_else(|| PhoneError::Session("journal missing right after it was created".to_string()))
    }
}
