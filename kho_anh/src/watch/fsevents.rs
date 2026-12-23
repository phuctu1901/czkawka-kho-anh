//! `FSEvents` streams: file-level change notifications for one folder, with replay from a saved event id.

use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::NonNull,
};

use dispatch2::{DispatchQueue, DispatchRetained};
use objc2_core_foundation::{CFArray, CFString, CFUUID};
use objc2_core_services::{
    ConstFSEventStreamRef, FSEventStreamContext, FSEventStreamCreate, FSEventStreamInvalidate, FSEventStreamRef,
    FSEventStreamRelease, FSEventStreamSetDispatchQueue, FSEventStreamStart, FSEventStreamStop,
    FSEventsCopyUUIDForDevice, FSEventsGetCurrentEventId,
};

/// `kFSEventStreamEventIdSinceNow`: only events from now on.
pub const SINCE_NOW: u64 = u64::MAX;
/// Seconds the system gathers events before calling back.
const LATENCY: f64 = 0.2;
const CREATE_IGNORE_SELF: u32 = 0x08;
const CREATE_FILE_EVENTS: u32 = 0x10;
const CREATE_WATCH_ROOT: u32 = 0x04;

/// `kFSEventStreamEventFlag...` bits.
pub mod flag {
    pub const MUST_SCAN_SUBDIRS: u32 = 0x1;
    pub const IDS_WRAPPED: u32 = 0x8;
    pub const HISTORY_DONE: u32 = 0x10;
    pub const ROOT_CHANGED: u32 = 0x20;
    pub const MOUNT: u32 = 0x40;
    pub const UNMOUNT: u32 = 0x80;
    pub const CREATED: u32 = 0x100;
    pub const REMOVED: u32 = 0x200;
    pub const INODE_META: u32 = 0x400;
    pub const RENAMED: u32 = 0x800;
    pub const MODIFIED: u32 = 0x1000;
    pub const IS_FILE: u32 = 0x1_0000;
    pub const IS_DIR: u32 = 0x2_0000;
    pub const IS_SYMLINK: u32 = 0x4_0000;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub path: PathBuf,
    pub flags: u32,
    pub id: u64,
}

type Sink = Box<dyn Fn(Vec<Event>) + Send>;

/// A running stream; dropping it stops the notifications.
pub struct Stream {
    raw: FSEventStreamRef,
    sink: *mut Sink,
    queue: DispatchRetained<DispatchQueue>,
}

// SAFETY: the stream reference may be used from any thread, and the sink is only called on the stream's own
// serial queue until `drop` has drained that queue.
unsafe impl Send for Stream {}

unsafe extern "C-unwind" fn on_events(
    _stream: ConstFSEventStreamRef,
    info: *mut c_void,
    count: usize,
    paths: NonNull<c_void>,
    flags: NonNull<u32>,
    ids: NonNull<u64>,
) {
    // SAFETY: `info` is the sink given to `FSEventStreamCreate`, alive until the stream is dropped. Without
    // `UseCFTypes` the paths are `count` C strings; flags and ids are arrays of `count` items.
    let events = unsafe {
        let paths = paths.as_ptr().cast::<*const c_char>();
        (0..count)
            .map(|i| Event {
                path: PathBuf::from(OsStr::from_bytes(CStr::from_ptr(*paths.add(i)).to_bytes())),
                flags: *flags.as_ptr().add(i),
                id: *ids.as_ptr().add(i),
            })
            .collect()
    };
    // SAFETY: see above.
    let sink = unsafe { &*info.cast::<Sink>() };
    sink(events);
}

impl Stream {
    /// Watches `path` (already resolved, no symlinks) and everything below it. `since` is an event id to replay
    /// from, or [`SINCE_NOW`]. With `ignore_self` changes made by this process are not reported.
    pub fn start(
        path: &Path,
        since: u64,
        ignore_self: bool,
        sink: impl Fn(Vec<Event>) + Send + 'static,
    ) -> Option<Self> {
        let path = CFString::from_str(path.to_str()?);
        let paths = CFArray::from_objects(&[&*path]);
        let sink: *mut Sink = Box::into_raw(Box::new(Box::new(sink)));
        let mut context = FSEventStreamContext {
            version: 0,
            info: sink.cast(),
            retain: None,
            release: None,
            copyDescription: None,
        };
        // Not `NoDefer`: it would deliver the first event of a group alone, and the two paths of a rename apart.
        let mut flags = CREATE_FILE_EVENTS | CREATE_WATCH_ROOT;
        if ignore_self {
            flags |= CREATE_IGNORE_SELF;
        }
        // SAFETY: every argument is valid for the call; the context is copied by the system.
        let raw = unsafe {
            FSEventStreamCreate(
                None,
                Some(on_events),
                &raw mut context,
                paths.as_opaque(),
                since,
                LATENCY,
                flags,
            )
        };
        if raw.is_null() {
            // SAFETY: the system did not take the sink.
            drop(unsafe { Box::from_raw(sink) });
            return None;
        }
        let queue = DispatchQueue::new("vn.khoanh.watch", None);
        // SAFETY: `raw` is a valid, not yet started stream.
        let started = unsafe {
            FSEventStreamSetDispatchQueue(raw, Some(&queue));
            FSEventStreamStart(raw)
        };
        let stream = Self { raw, sink, queue };
        started.then_some(stream)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: `raw` is the stream created in `start`. After `Invalidate` no new callback is queued; the
        // empty job waits for one that is running, and only then the sink is freed.
        unsafe {
            FSEventStreamStop(self.raw);
            FSEventStreamInvalidate(self.raw);
            self.queue.exec_sync(|| {});
            FSEventStreamRelease(self.raw);
            drop(Box::from_raw(self.sink));
        }
    }
}

/// Identifies the event history of the volume holding `path`. `None` when the volume keeps no history (read
/// only, or mounted hidden); a different value than last time means saved event ids are meaningless.
pub fn volume_uuid(path: &Path) -> Option<String> {
    let device = std::fs::metadata(path).ok()?.dev();
    // SAFETY: plain query by device number.
    let uuid = unsafe { FSEventsCopyUUIDForDevice(i32::try_from(device).ok()?) }?;
    Some(CFUUID::new_string(None, Some(&uuid))?.to_string())
}

/// The newest event id of this Mac; ids only grow.
pub fn current_event_id() -> u64 {
    // SAFETY: no arguments, no preconditions.
    unsafe { FSEventsGetCurrentEventId() }
}
