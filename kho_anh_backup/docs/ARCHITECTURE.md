# kho_anh_backup architecture

Encrypts every library file on the Mac and stores it on Google Drive so that Google sees neither content nor names,
and restores from Drive plus the recovery code alone. Library crate: the app (`kho_anh/`) wires it to Tauri commands.

## Modules

| File | Role |
|------|------|
| `keys.rs` | `BackupKey` (age X25519 identity, recovery code), `ObjectId` derivation |
| `secrets.rs` | `SecretStore` trait, `KeychainStore` (macOS generic passwords), `MemorySecretStore` |
| `crypto.rs` | Streaming age encryption/decryption with BLAKE3 (plaintext) and MD5 (ciphertext) in the same pass |
| `manifest.rs` | Versioned remote index, path safety |
| `drive/auth.rs` | OAuth 2.0 installed-app flow: loopback redirect, PKCE, refresh |
| `drive/client.rs` | Authenticated calls with retry/backoff, metadata operations |
| `drive/upload.rs`, `download.rs` | Resumable upload, ranged download |
| `throttle.rs` | Bandwidth limit shared by all transfers |
| `state/` | SQLite state store: per-file states, objects, open sessions, folder ids |
| `remote.rs` | Folder layout on Drive, manifest upload/download |
| `backup/` | `BackupEngine`: planning, worker threads, finishing, `prune` |
| `restore.rs` | `RestoreEngine` |
| `progress.rs` | Progress snapshots and speed |

## Encryption and key

- One age v1 file per library file, X25519 recipient, binary (not armored), written by the `age` crate in a stream
  (64 KiB chunks); nothing is buffered whole. `tests/integration/restore_tests.rs` downloads an object from the fake
  Drive and decrypts it with the stock `age` CLI (skipped when neither `age` nor `rage` is installed) and with the
  upstream `age` library using only the recovery code text.
- The recovery code is the canonical `AGE-SECRET-KEY-1...` string, so a text file holding it is a valid `age -i`
  identity file. `recovery_code_grouped` adds spaces for copying; import ignores whitespace, case and extra dashes,
  and the Bech32 checksum rejects typos.
- The key lives in the Keychain (service `vn.khoanh.app`, account `backup-identity`). `BackupKey::save` refuses to
  replace a different key.
- age X25519 is not post-quantum. The Rust `age` crate (0.11) has no hybrid recipient yet; switching later means
  re-encrypting, which the content-addressed layout allows object by object.
- What Drive still learns: number of objects, their sizes (plaintext size plus about 0.03 %), upload times, and the
  two-character shard of each id.

Measured on the M1 Pro (release build, one thread, machine under other load): encrypt + BLAKE3 + MD5 about
180-230 MB/s, decrypt + BLAKE3 about 200-330 MB/s. The network, not the CPU, bounds a backup.

## Object ids

`name_key = BLAKE3-derive-key("vn.khoanh.app 2026-12-17 backup object id v1", recovery code)` and
`object_id = hex(BLAKE3-keyed(name_key, BLAKE3(plaintext)))`.

- Content addressed: identical files share one object, and the id is known only after reading the file once.
- Keyed: without the key nobody can test whether a known file is in the backup; the id says nothing about the name.
- Deterministic from the recovery code, so a new Mac recognizes existing objects.

## Remote layout

```text
Kho Anh Backup/                          appProperties khoAnhRole=root
  objects/<first 2 hex of id>/<id>.age   256 shard folders, created on first use
  manifests/manifest-<generation>.age    newest two kept
  db/<id>.age                            latest database snapshot only
```

Sharded folders rather than one flat folder with `appProperties`:

- Drive allows 500,000 items directly in a folder; 256 shards move that limit far out of reach and keep the Drive
  web UI usable for the "download one file by hand" scenario.
- Listing is never needed in normal operation: the manifest and the state store map object id to Drive file id. A
  flat folder would only make sense if listing by property replaced the manifest, and `files.list` returns at most
  1000 entries per page, so that would cost a page per thousand objects on every start.
- Cost: one lookup-or-create per shard, cached in the state store.

The root folder is found by its private `appProperties` marker and name, not by path, so it survives being moved.
`drive.file` scope: the app sees only files created with the same OAuth client, which is all it needs.

## Manifest

JSON (`format`, `version`, `generation`, `created_at`, `files`, `unreferenced`, `db_snapshot`), age-encrypted. Each
file entry: relative path, mtime (ns), and its object (id, plaintext BLAKE3 and size, Drive file id, ciphertext size
and MD5). `unreferenced` lists objects still on Drive that no current path points to.

- Versioning: readers check `format` and `version` before parsing the body; unknown fields are ignored, a higher
  version is refused with `UnsupportedManifestVersion`. Bump the version only for changes old readers would misread.
- Each upload is a new file with the next generation number; older generations beyond the newest two are deleted.
  A reader takes the highest generation that decrypts and falls back to the previous one.
- Uploaded at the end of a run when something changed, and every `manifest_interval` (10 minutes) during a run.
  A stopped run does not upload it; `BackupEngine::upload_manifest` exists for that.
- Single writer assumed: two Macs backing up into the same folder at the same time would race on generations.
- Database snapshot: `BackupHooks::db_snapshot` is asked once per run that was not stopped, after the last file and
  before the final manifest, for a consistent copy (`snapshot_sqlite` makes one with SQLite's backup API). It is
  stored like an object in `db/`, skipped when unchanged, and replaces its predecessor after the manifest points to
  the new one. Returning `None` keeps the snapshot already on Drive.

## State store

Own SQLite file. `files` (path, size, mtime, object id, status, error, last run seen), `objects` (ciphertext size and
MD5, Drive file id or open session URI + offset + cache file name), `meta` (folder ids, manifest generation, dirty
flag).

```text
pending --encrypt, open session--> uploading(session uri, offset) --last byte, MD5 ok--> uploaded
   ^                                    |                                   |
   |<---- session rejected / MD5 bad ---+                                   +-- size or mtime changed --> pending
   +<---- failed(error) on the next run
```

- A file is skipped when it is `uploaded` with the same size and mtime. Otherwise it is read once; if its object
  already exists the file is only recorded (dedupe).
- The state is a cache of the remote truth. On a new or foreign state database (root folder id differs) it is reset
  and rebuilt from the remote manifest, so a new Mac or a lost cache never re-uploads: restored files keep their
  mtime and are skipped unread, others are hashed and recognized.
- Rows for unfinished files the caller no longer lists are dropped at the start of a run, with their sessions.
- `StateStore::rename_file(old, new)` is for a file the app itself moved inside the library (the organizer and its
  undo): the record, uploaded or in flight, follows the file and the manifest is marked dirty, so the next run reads
  and uploads nothing and publishes a manifest with the new path only. Without it the old path would stay in the
  manifest (append-only) and a full restore would recreate the file in both places. Files moved outside the app are
  not renamed: the next run recognizes their content (no upload) and the old path stays until pruned.

## Errors

`BackupError` displays in English, for logs. `BackupError::kind()` gives an `ErrorKind` without wording (I/O errors
split into file not found, permission denied, disk full and other); a failed file is stored in the state store with
that kind's stable code (`files.error_kind`, schema version 2, added by `ALTER TABLE` on open) next to the English
text, and comes back from `StateStore::failures` and `RestoreSummary::failed` as `FileFailure { path, kind,
message }`. The app words kinds in Vietnamese (`kho_anh/src/backup/messages.rs`). A code never changes meaning; an
unknown code reads as `Io`.

## Hooks

`BackupEngine::run_with(files, &dyn BackupHooks, stop)`; `run` is the same with a progress closure only. The hooks are
the contract with the caller, nothing may be inferred from the order of progress snapshots:

- `progress`: throttled snapshots, informational.
- `before_read(file)`: on a worker thread right before the engine opens that library file, before any cache space is
  reserved; not called for skipped files or for an upload resumed from the cache. The caller may block in it to pause
  the run (the app does while the user waits for pictures from the same drive) and must return once `stop` is raised;
  the engine checks `stop` right after it.
- `db_snapshot`: see Manifest.

## Upload

Encrypt to a temporary file in the caller's cache directory, then upload it. Not true streaming, because:

1. the object id (the remote name, and the dedupe decision) needs the BLAKE3 of the whole plaintext first;
2. age encryption is randomized, so resuming after a restart needs the very same ciphertext bytes;
3. the ciphertext MD5 must be known to compare with Drive's `md5Checksum`.

Streaming would mean reading every file twice and losing resume across restarts. The cost is one sequential write of
each ciphertext. Disk use is bounded by `max_temp_bytes` (4 GiB default; a single larger file is admitted alone) plus
at most one interrupted ciphertext per worker; leftovers are cleaned at the start of each run.

Protocol (`drive/upload.rs`): `POST .../files?uploadType=resumable` returns the session URI, which is persisted
before any byte is sent. Chunks of 8 MiB (`Content-Range: bytes a-b/N`); 308 with `Range` gives the confirmed offset,
which is persisted. After any failure, and on every start, `Content-Range: bytes */N` asks Drive where the session
stands; the upload continues there. 404/410 or another 4xx means the session is gone: a new one is opened with the
same ciphertext. The final response carries `md5Checksum`; a mismatch trashes the remote copy, fails the file and the
next run uploads it again. Rate limits (403 `rateLimitExceeded`/`userRateLimitExceeded`, 429), 5xx and transport
errors back off exponentially with jitter (1 s to 64 s, 8 attempts); 401 refreshes the token once. Workers (4) upload
different objects in parallel; identical content met concurrently is serialized so it becomes one object.

Errors that doom the whole run (no network after all retries, sign-in required, quota exceeded) end it with `Err` and
leave files pending or uploading; errors of one file mark it `failed` and the run goes on.

## Append-only

Nothing is deleted from Drive except through `BackupEngine::prune(object_ids, permanently)`. Changed or locally
deleted files leave their objects in place (`StateStore::unreferenced_objects`, `files_not_seen_in`). Not counted as
backup data and therefore replaced automatically: old manifest generations, superseded database snapshots, and an
upload that failed its MD5 check (moved to the trash, never recorded).

## Restore

`fetch_manifest`, then `restore(manifest, All | Paths, target)`. Per object: download the ciphertext into
`<target>/.kho-anh-restore/<id>.part` (continues with `Range` where the part file ends), decrypt to a temporary
plaintext while hashing, compare BLAKE3 and size with the manifest, then rename into place and set the mtime. Paths
sharing an object are copied locally. An existing identical file is skipped; an existing different file is reported
as a conflict and left alone. Manifest paths are validated so they cannot leave the target. Running again continues.

## Restoring the app database on a new Mac

The library database (albums, favorites, people, trash state, the index itself) travels as the snapshot in `db/`.
`RestoreEngine::restore_db_snapshot(manifest, destination)` writes it as a plain SQLite file, verified against the
BLAKE3 in the manifest; it never replaces an existing different file. The app exposes it as the command
`restore_library_snapshot(target)`, which writes `<target>/library-restored-<YYYYMMDD-HHMMSS>.db` (the time the
snapshot was taken) and refuses the app data folder and the library, so the live database is never touched.

Adopting the snapshot is a manual, deliberate step:

1. On the new Mac install the app, enter the same OAuth client (Client ID and secret), sign in to Google and import
   the recovery code. Restore the photos into a folder (`restore_start`), then the snapshot into any other folder.
2. Quit Kho Anh (Cmd+Q; check that no `kho_anh` process is left).
3. In `~/Library/Application Support/vn.khoanh.app/` move `library.db`, `library.db-wal` and `library.db-shm` away
   (keep them as a fallback), then copy the restored file there as `library.db`. Do not copy a `-wal` or `-shm`.
   Leave `backup-state.db` alone: it is a cache that rebuilds itself from the remote manifest.
4. Put the restored photos at the same absolute path the library had on the old Mac before starting the app (for
   example an external drive with the same volume name and folder). The index stores absolute paths: rows whose
   files are found keep their albums, favorites and people; rows whose root folder is missing are only shown as
   offline. Do NOT point the library folder in Settings at another path to "fix" this: rows outside the configured
   folders are dropped by the next scan, and the files would be indexed as new pictures without their albums.
5. Start the app and run "Quet thu vien". Thumbnails are rebuilt; AI results are in the database and are kept.

The snapshot is as old as the last finished backup run (`backup_remote_summary().snapshotAt`); changes made after it
are not in it. A snapshot written by a newer app version than the one installed must not be adopted: update the app
first (the schema version is `PRAGMA user_version`).

## OAuth

Installed-app flow with PKCE (S256) and a loopback listener on `127.0.0.1:<random port>`; callbacks without the
matching `state` are ignored. Scope `drive.file` only, which also covers `about.get` for e-mail and quota. The refresh
token is stored in the Keychain (`google-refresh-token`); access tokens stay in memory. `invalid_grant` on refresh
removes the token and surfaces `SignInRequired`.

## Assumptions about Google not verified against a live account

Checked against the public documentation, exercised only against the fake Drive:

- a 308 answer without `Location` is returned as-is by the HTTP client and carries `Range: bytes=0-N`;
- sending `Authorization` on session URI requests is accepted;
- `fields` on the session-initiating request shapes the final response (the code falls back to `files.get` when
  `md5Checksum` is missing);
- an aborted chunk leaves a multiple of 256 KiB in the session;
- `appProperties has { key=... and value=... }` works under `drive.file` and `about.get` returns
  `user.emailAddress` with that scope;
- deleting a folder as the creating app removes its children;
- files are visible only to OAuth clients of the project that created them.

`examples/drive_smoke.rs` checks the first five in one run.
