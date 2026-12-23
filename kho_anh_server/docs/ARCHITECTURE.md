# kho_anh_server architecture

An HTTP server that speaks enough of the Immich API for the official Immich phone app (and the Immich CLI and
immich-go) to log in and back photos and videos up into the Kho Ảnh library. Upload only. No Tauri dependency; the
app starts and stops it through the library API below. The wire protocol, the endpoint table and the version bump
procedure are in `PROTOCOL.md`.

## Library API (what the app wires)

```rust
use kho_anh_server::{Config, LibrarySink, Server, Store};

// Account setup works with or without a running server.
let store = Store::open(&data_dir)?;                 // <data_dir>/server.sqlite3
store.set_owner("me@example.com", "password", "Name")?;   // Argon2id; at least 8 characters

let sink = LibrarySink::new(&library_root)           // the USB import's destination folder
    .with_known_content(index);                      // optional: Arc<dyn KnownContent>, BLAKE3 lookup
let mut config = Config::new(&data_dir, Arc::new(sink));  // 0.0.0.0:2283, 256 MiB free-space floor
config.on_event = Some(Arc::new(|event: &ServerEvent| { /* forward to the UI */ }));
let handle = Server::start(config)?;                 // returns once the port is open

handle.local_addr();   // SocketAddr actually bound
handle.status()?;      // ServerStatus: devices (online flag), uploads in flight, last upload, totals
handle.subscribe();    // EventReceiver (tokio broadcast) with the same events as the callback
handle.store();        // &Store: sessions(), revoke_session(), create_api_key(), forget_missing_files(), ...
handle.stop();         // graceful, blocks at most shutdown_grace + 2 s; also runs on drop
```

- `Server::start` and `Handle::stop` are ordinary blocking calls; the server owns a two-thread tokio runtime, so
  they are safe from a Tauri command, a plain thread or inside another runtime.
- `ServerEvent` (serde, `type` tag, camelCase): `started`, `stopped`, `deviceConnected`, `deviceLoggedOut`,
  `loginFailed {remote, lockedOut}`, `uploadStarted`, `uploadProgress` (every 4 MiB), `uploadFinished {outcome}`
  with `UploadOutcome::Stored(StoredFile) | Duplicate | Failed`, `lowDiskSpace`. `StoredFile.path` is the
  absolute path to index. The callback runs on a server thread and must return quickly.
- `UploadSink` is the seam to the library: `root`, `staging_dir`, `free_bytes`, `has_content`, `place`.
  `LibrarySink` is the implementation for a `Năm/Tháng` library; tests use it over temporary folders.
- After the user undoes an import or deletes files, call `store.forget_missing_files(&library_root)`: rows whose
  file is gone are dropped and reported to the phone as deleted, so it backs those items up again. It refuses to
  run when the root is missing (unplugged drive). Rows recorded through `has_content` have no path and are kept.
  Files the app moved or renamed inside the library also count as gone, so tell the store about them first with
  `store.rename_path(from, to)` (root-relative); `with_known_content` is the net below that (a re-upload of
  moved content is recorded without a second copy).
- `KnownContent::has_file(blake3, size)` is what the server asks; the default forwards to `has_blake3`. An index
  that knows hashes for only some files overrides it and hashes its files of that exact size on demand.
- `StoredFile.companion_moved` carries the absolute `(from, to)` of a Live Photo video that was renamed while its
  photo was placed, so the app can follow the move in its own index.
- After an import journal was undone call `LibrarySink::close_journal()`, otherwise uploads of the same run keep
  appending to the undone journal and are missing from the import list.
- `examples/serve.rs` runs all of this from a terminal for trying a phone before the app is wired.

## Modules

| Path | Role |
| --- | --- |
| `src/server.rs` | `Server::start`, `Handle`: runtime, bind, graceful stop, status, stale `*.part` cleanup |
| `src/config.rs`, `src/events.rs`, `src/error.rs` | public configuration, events/status, `ServerError`; `ApiError` is the HTTP error shape |
| `src/state.rs` | shared request state, event fan-out, login rate limiter, "log unknown route once" |
| `src/version.rs` | the Immich version, feature level and accepted extensions, in one place |
| `src/http/mod.rs` | router: public routes, protected routes behind `auth::require_auth`, limits, fallbacks |
| `src/http/auth.rs` | credentials: cookie, `x-immich-user-token`, `x-immich-session-token`, bearer, `sessionKey`, `x-api-key`, `apiKey`; cross-origin cookie requests are refused |
| `src/http/upload.rs`, `commit.rs` | streaming multipart to the staging folder; validation, dedupe, placement, row |
| `src/http/sync.rs` | `/sync/stream` (JSON lines from checkpoints) and `/sync/ack` |
| `src/http/socket.rs` | minimal Socket.IO over a websocket |
| `src/http/account.rs`, `discovery.rs`, `assets.rs`, `stubs.rs`, `wire.rs` | the remaining endpoints and the JSON builders |
| `src/db/` | SQLite (`rusqlite` bundled, WAL, `synchronous=FULL`, `user_version` migrations): owner, sessions, API keys, assets, deletions, metadata, albums, sync checkpoints |
| `src/storage/` | `UploadSink`, `LibrarySink`, journal writer, file-name sanitizing, exclusive rename |

## An upload, step by step

1. `require_auth` resolves the session or API key. A known `x-immich-checksum` is answered `200 duplicate` before
   the body is read. Free space is checked against the floor plus the announced length; below it the answer is
   `400 Quota has been exceeded!` (the one message that makes the phone stop its run) and a `lowDiskSpace` event.
   Whenever the answer is decided before the body ended, the rest of the body is read and discarded first, so
   the client receives the answer instead of a reset connection.
2. The file part streams into `<library>/.kho-anh-import/wifi-uploads/<uuid>.part` while SHA-1 and BLAKE3 are
   computed. The staging folder is on the library volume, so placing is a rename. It is not numeric, so the USB
   import's cleanup of its own work folders leaves it alone. Each chunk has an idle timeout; the size is capped.
3. Only a complete multipart body goes on. The SHA-1 is compared with the announced one, the size with `fileSize`
   when sent. A dropped connection, a timeout or any refusal drops the handler, and the `.part` file with it
   (`StagedFile`'s `Drop`); `Flight`'s `Drop` reports `uploadFinished: failed`. Leftovers of a crash are removed
   at the next start.
4. `commit` runs on a blocking thread under one lock: look the SHA-1 up (duplicate → `200`, no file), ask the sink
   `has_content` (the library already has it → row only), otherwise `place`.
5. `LibrarySink::place` mirrors `kho_anh_iphone` (its helpers are private, so the logic is repeated in
   `src/storage/`): folder `<YYYY>/<MM>` from the client's creation time in the Mac's time zone (`undated/` when
   the year is outside 1971..=next year), the sanitized original name, ` (n)` before the extension on a name
   collision, an identical file already at the target counts as placed, modification time set to the capture
   time, `fsync`, a journal line flushed **before** the rename, then `renamex_np(RENAME_EXCL)` with a
   check-then-rename fallback where the file system lacks it (exFAT). Nothing is ever replaced.
6. The asset row is inserted (SHA-1 unique) with name, dates, device and session ids, visibility and the
   Live Photo link; metadata items are stored; the websocket event goes out; `uploadFinished: stored` is emitted;
   the client gets `201`.

A crash between rename and insert leaves a file without a row: the phone uploads it again, `place` finds the
identical file under the same name and only the row is added.

**Live Photos.** The phone uploads the video first, then the still with `livePhotoVideoId`. The still is placed
in the video's folder. When the two original names share a stem, they keep one stem on disk: if the still needs
` (n)`, the already placed video is renamed to the same number (journaled as a new line; the old line then points
at nothing, which undo and resume skip).

**Journal.** `<library>/.kho-anh-import/<id>.jsonl` in the USB import's format (`start` line, then one `file` line
per placed file, plus `source: "immich"` and `sha1`, which the reader ignores). A new journal starts per device and
after 30 minutes without uploads, so the app's import list shows Wi-Fi backups as separate, undoable imports.
`tests/mobile_replay.rs` reads and undoes them with `kho_anh_iphone::{list_imports, imported_files, undo_import}`.

## How the phone knows what is stored

Through `/sync/stream` only: each asset row carries the base64 SHA-1; the app compares it with its own hashes.
Rows are ordered by one `update_seq` counter; the acknowledgement of a row is `<Type>|<update_seq>` and is stored
per session and type, so a stream sends only what that session has not acknowledged. Sessions, checkpoints and
assets are in SQLite: after a restart of the Mac app the phone keeps its login and re-sends nothing.

## Security

- Nothing listens until `Server::start`; the default bind is `0.0.0.0:2283`. Plain HTTP by design: use it on the
  home network or over Tailscale (WireGuard encrypts the path). Do not forward the port to the internet.
- One owner account. Password: Argon2id; a wrong e-mail costs the same time as a wrong password. Session tokens
  and API keys are 256 random bits, stored as SHA-256. Neither passwords nor tokens are logged; request logging
  (debug level) prints paths without queries.
- Failed logins: 5 per address, then `429` for 5 minutes; 50 overall lock everyone out for the window.
- Everything except discovery, version/config and login needs credentials, unknown routes included.
- No CORS headers are sent, so browsers on other origins cannot read answers; cookie-authenticated
  state-changing requests with a foreign `Origin` or `Sec-Fetch-Site` get `403`.
- Limits: JSON bodies 8 MiB, files 64 GiB, 30 s per request other than uploads, 120 s idle per upload chunk.
  Not covered: a client that opens a connection and sends its headers very slowly (hyper via `axum::serve` has
  no header timeout here); acceptable on a private network.
- File names: only the last path component is used, separators and characters exFAT rejects become `_`, leading
  dots are removed; the result is joined to a folder name the server computes itself. No request reads a file
  back, so there is no download surface and no directory listing.
- The database file is created with mode `600`.

## Verification

- `cargo test -p kho_anh_server`: unit tests; `tests/contract.rs` holds every route against the vendored Immich
  schemas; `tests/mobile_replay.rs` replays the phone's sequence including the websocket and a restart;
  `tests/failures.rs` and `tests/access.rs` cover cut connections, wrong checksums, duplicates, the disk floor,
  oversize bodies, hostile names, bad credentials, rate limiting and unknown routes.
- Real clients, run against `examples/serve.rs` on a loopback port with generated media: `@immich/cli` 4.0.1
  (`login`, `upload --recursive`, rerun finds only duplicates, `--album`), immich-go
  (`upload from-folder --pause-immich-jobs=FALSE`; it has no admin job API to pause here), and the official
  `socket.io-client` for the websocket.
- **Not yet run against a real iPhone.** What to watch on the first run is listed in the crate's `CLAUDE.md`.
