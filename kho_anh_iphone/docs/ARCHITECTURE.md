# kho_anh_iphone architecture

Copies new photos and videos from an iPhone on a USB cable into `<destination>/<YYYY>/<MM>/`, through
`ImageCaptureCore`. The phone is only ever read: the crate has no code path that deletes, renames, uploads or
changes anything on it, and every download passes `ICDeleteAfterSuccessfulDownload = false` explicitly.

## Modules

| File | Role |
|------|------|
| `device.rs` | `PhoneSource`: the trait between the engine and a device (list devices, list items, download one) |
| `macos/` | `ImageCaptureSource`, the real `PhoneSource`; `other_os.rs` is the "not supported" stand-in |
| `model.rs` | Plain data; `PhoneDevice`, `ImportPlan`, `ImportStatus`, `ImportRecord` serialize as the API contract |
| `library.rs` | `LibraryIndex`: the caller's "do we have this?" lookups; `MemoryLibraryIndex` |
| `group.rs` | Files that travel together: same folder and stem (Live Photo, RAW + JPEG), device-reported sidecars |
| `plan.rs` | `plan_import`: new / already present per file, from metadata only |
| `engine/` | `Importer`: download, verify, hash, name, journal, move; `place.rs` picks names, `workspace.rs` the folders |
| `journal.rs` | JSON-lines journal per import; `list_imports`, `imported_files`, `undo_import`, resume |
| `dates.rs` | Capture date: device date, refined by EXIF `DateTimeOriginal` after the download |
| `fsutil.rs` | Free space, BLAKE3 of a file, rename that never replaces |

## Device layer and threading

`ImageCaptureCore` delivers device and browser delegate callbacks on the main thread (SDK header `ICDevice.h`:
"Unless otherwise noted, all delegate callbacks will occur on the main thread"). So:

- All framework objects (`ICDeviceBrowser`, `ICCameraDevice`, `ICCameraFile`, the delegate) are created, used and
  dropped on the main thread. They sit in a thread-local in `macos/main_thread.rs` and never cross threads.
- `ImageCaptureSource` is `Send + Sync` and holds only `Arc<Shared>`: a mutex with the device list, the finished
  catalogs and the active download, plus a condition variable. Callbacks write it, callers read it.
- Callers reach the main thread by queuing a closure on the main dispatch queue (`dispatch2`). Nothing blocks
  the main thread; callbacks only copy metadata and send on channels.
- Framework requests are made outside the thread-local borrow, so a callback fired from inside a request cannot
  re-enter it; the two download callbacks touch only `Shared`, so they are safe on any thread.

Rules for the integrator:

- The main thread must run a run loop. Tauri/AppKit does. A command-line program calls `run_main_loop()` on its
  main thread and works on another one (see `examples/common/mod.rs`).
- `ImageCaptureSource::start()` may be called from any thread, including the main one (for example in Tauri's
  `setup`): it queues the browser's creation onto the main thread itself. One source per process; keep it for as
  long as device events are wanted, drop it to close sessions and stop browsing.
- `devices()` and `subscribe()` never block. `list_items`, `download`, `Importer::plan` and `Importer::run` wait
  for the main thread and return `PhoneError::CalledOnMainThread` when called on it. Tauri runs non-async
  commands on the main thread, so the `phone_plan_import` / `phone_start_import` commands must be `async` or
  spawn a thread.
- One download at a time.

Device life cycle: the browser looks for cameras attached to this Mac (`ICDeviceTypeMaskCamera |
ICDeviceLocationTypeMaskLocal`), mass-storage cameras are skipped. For each device a session is opened right
away with `mediaPresentation = ICMediaPresentationOriginalAssets` (HEIC/HEVC originals instead of converted
JPEG/H.264). Items arrive through `cameraDevice:didAddItems:`; `deviceDidBecomeReadyWithCompleteContentCatalog:`
makes the device `ready`. Lock state comes from `isAccessRestrictedAppleDevice`, from an open error
`ICReturnDeviceIsPasscodeLocked` (-9943, also "not trusted") and from the two access-restriction callbacks. After
an unlock the session is closed and opened again so there is exactly one clean catalog; item ids are never reused,
so an id from before the restart fails with `ItemNotFound` instead of naming another file.

`PhoneDevice.locked` means "unlock the phone and tap Trust"; `ready` means the catalog is complete; `itemCount`
counts images and videos. The extra field `icloudPhotosEnabled` mirrors `ICCameraDevice.iCloudPhotosEnabled`.

Each file reports name, size, capture date (`exifCreationDate`, else `creationDate`, else `fileCreationDate`),
modification date, UTI, the folder path (`DCIM/100APPLE`), and relations: files listed in another file's
`sidecarFiles` get `sidecar_of`, `pairedRawImage` sets `paired_raw`.

Download uses `requestDownloadFile:options:downloadDelegate:didDownloadSelector:contextInfo:` with the target
folder, `ICSaveAsFilename` = original name, `ICOverwrite = false`, no sidecars. The name actually written is read
back from `ICSavedFilename`. Progress comes from `didReceiveDownloadProgressForFile:`; cancelling calls
`cancelDownload` and waits up to 10 s for the confirmation. Unplugging or locking ends the active download at
once; a download silent for 300 s is given up on.

Info.plist and entitlements: the app is not sandboxed, and `ImageCaptureCore` has no authorization API on macOS
(`requestContentsAuthorization...` is iOS only), so no key or entitlement is needed for the device itself.
`NSRemovableVolumesUsageDescription` is recommended because the library is on a removable volume. A sandboxed build
is reported (not documented) to need `com.apple.security.device.usb`; not relevant here.

## Planning

`plan_import` groups the items, then decides per file, cheapest check first:

1. not an image or video: ignored (sidecars only when `ImportOptions::include_sidecars`),
2. journaled by an earlier, not undone import and still in place: `ImportedBefore`,
3. `LibraryIndex::has_name_size(lowercase name, size)` or `has_date_size(local capture time, size)`: `InLibrary`,
4. a file of that name and size already in the target folder: `InLibrary`,
5. otherwise `New`.

Steps 2-4 never download. They can be wrong only if two different files share name and byte size, or capture
second and byte size; such a file stays on the phone and is not imported. After the download the BLAKE3 of the
file is checked with `LibraryIndex::has_hash`, which is exact.

The target folder comes from the capture date of the group's leading file (the photo of a Live Photo) in local
time; files without a usable date go to `undated/`. Free space: `new_bytes + 256 MiB` must be available, checked by
`Importer::run` before anything is created.

## Engine

Per group, in device order:

1. Download each new file into `<destination>/.kho-anh-import/<import id>/` (or `ImportOptions::staging_dir`).
2. Verify the size against the catalog and compute BLAKE3. Content the index or this run already has is dropped.
   With a staging folder the file is then copied to the work folder and the copy's hash is checked.
3. Refine the date with EXIF `DateTimeOriginal` of the photo (JPEG, PNG, HEIC; videos keep the device date).
4. Pick names in `<YYYY>/<MM>/`: the original name, or ` (n)` for the whole group when a different file holds a
   name; a file that is already there byte for byte is skipped.
5. Set the modification time to the capture time, flush the file, append the journal line (flushed), then move
   with a rename that never replaces (`renamex_np(RENAME_EXCL)`, check-then-rename where unsupported).

A failing file is recorded in `ImportStatus::errors` as a `Failure` (`kind: FailureKind`, the file name, and the
English text it displays and serializes as) and the run goes on. Every `PhoneError` maps to a `FailureKind`
(`PhoneError::kind`, I/O errors split into not found, permission denied and disk full); the app words kinds in
Vietnamese (`kho_anh/src/phone/messages.rs`), this crate's texts are for the log only. Cancel, an unplugged or locked device,
or a journal that cannot be written end the run; what was placed stays placed and journaled. `Importer::run`
returns `ImportOutcome` with the placed files for the app to index; the `indexing` stage is the app's to set.

Journal: `<destination>/.kho-anh-import/<import id>.jsonl`, the id is the start time in milliseconds. First line
`{"kind":"start","importId":..,"deviceId":..,"deviceName":..,"startedAt":..}`, then one
`{"kind":"file","path":"2024/03/IMG_1.HEIC","name":..,"size":..,"blake3":..,"takenAt":..,"deviceFolder":..,
"deviceCreated":..}` per file, written before the move. A line without its file (crash in between) is ignored by
resume and undo. `undo_import` hands each file to the caller's closure (move to Trash) only if size and BLAKE3
still match, and renames the journal to `.jsonl.undone` when nothing failed.

Resume: start again. Work folders of crashed runs are removed, journaled files are skipped without a download,
anything else is caught by the checks above. Only one import may run per destination.

## exFAT

Verified on an exFAT disk image (macOS 27): the whole test suite passes with the temporary folder on it.

- `renamex_np(RENAME_EXCL)` returns `ENOTSUP` there, so the move is "check the name is free, then rename"; safe
  because the importer is the only writer of those names.
- No hard links are used. Downloads go to a work folder on the same volume, so placing is a rename, not a copy.
- Names are compared by the file system (case-insensitive), index lookups use lowercase names.
- Modification times have 2 s resolution; tests allow that.
- Directory listings are avoided: planning does one `stat` per new file, nothing is enumerated.
  `MemoryLibraryIndex::from_folder` does walk the tree and is meant for the examples only.

## What Apple documents, and what is unknown

- iCloud Photos with "Optimize iPhone Storage": Apple says some photos or videos "might not be available for
  import" because the originals are in iCloud (https://support.apple.com/en-us/102302) and asks to download
  originals to the phone first when importing to a PC (https://support.apple.com/en-us/120267). Whether
  `ImageCaptureCore` hides such items or lists a small local derivative is not documented; user reports disagree.
  Nothing in the API fetches from iCloud. `iCloudPhotosEnabled` tells the app when to warn.
- "Transfer to Mac or PC" (Settings > Apps > Photos): with "Automatic" media "might be converted to JPEG or
  H.264" (https://support.apple.com/en-us/116944). The API-side switch is `ICCameraDevice.mediaPresentation`
  (`ICMediaPresentationConvertedAssets` = 1, the default, `ICMediaPresentationOriginalAssets` = 2; SDK header
  `ICCameraDevice.h`). This crate always asks for originals. Whether the phone setting can override that is not
  documented. In converted mode the reported size of a JPEG includes padding (`ICTruncateAfterSuccessfulDownload`
  in `ICCameraItem.h`), which would fail the size check here.
- Wi-Fi: nothing documents importing from a Wi-Fi-paired iPhone through `ImageCaptureCore`; the browser mask asks
  for local devices only. Treat import as USB only.
- Dates: `creationDate` is "usually the same as the EXIF creation date" (header). PTP dates carry no time zone.

## Not yet verified on hardware

No iPhone was connected while this was written. `phone_list` was run without a device: the browser starts on the
main thread, the delegate class registers, the first scan completes, nothing crashes. Everything below needs a
phone:

1. `phone_list --wait 30`: the phone appears, name and id are sensible, the logged transport is USB.
2. Locked or untrusted phone: `locked` is true; after unlock + Trust it turns false and the catalog loads without
   restarting the program (do the access-restriction callbacks arrive? does the device get re-added?).
3. Catalog: `deviceDidBecomeReadyWithCompleteContentCatalog` fires; time for the full library; item count
   plausible against the Photos app.
4. Originals: names end in `.HEIC`/`.MOV`, not `.JPG`, with the phone on "Automatic"; no "converted files"
   warning in the log.
5. Live Photos: does the `.MOV` arrive as its own item, as a `sidecarFiles` entry, or both; is each listed once.
   Edited photos: `IMG_E....` and `.AAE` naming.
6. Dates: `created` printed by `phone_list` equals the capture time shown on the phone (time zone!).
7. `phone_import --dest <tmp> --limit 3`: files arrive, size check passes (catalog size equals bytes received),
   the saved name is reported, progress callbacks arrive, placed files land in the right month with the right
   modification time. Run it twice: the second run places nothing.
8. Download straight into a folder on the exFAT SSD: does the framework write there (it may write from a helper
   process without access to removable volumes)? If not, use `ImportOptions::staging_dir`.
9. Cancel during a large video: `cancelDownload` answers within 10 s and leaves no partial file behind.
10. Unplug and lock during a download: the run ends with one clear error.
11. iCloud Photos with optimized storage: what is listed and what the downloaded bytes are for a photo whose
    original is only in iCloud.
12. Inside the Tauri app: `start()` from `setup`, events through `subscribe()`, no beach ball while a 30k catalog
    loads.

## Known limits

- A Live Photo half imported later than its other half is placed by the device date of the photo; if EXIF had moved
  the first half to another month the halves end up in different folders.
- ProRAW (`.DNG`) and videos are not date-refined; they use the device date.
- Sidecars (`.AAE`) are skipped by default.
