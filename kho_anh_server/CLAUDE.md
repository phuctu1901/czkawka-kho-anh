# kho_anh_server

Immich-compatible upload server: the official Immich phone app (also `@immich/cli`, immich-go) logs in and backs
photos/videos up into the Kho Ảnh library over Wi-Fi. Upload only; never add endpoints that serve or delete
library files. No Tauri dependency: the app uses `Server::start(Config) -> Handle` (`docs/ARCHITECTURE.md`).

- The protocol was traced from Immich `v4.0.1`, not from memory: `docs/PROTOCOL.md` has the request sequence, the
  endpoint table (real vs stub) and the bump procedure. The version lives only in `src/version.rs`.
- Immich is AGPL-3.0. Learn the wire format from its spec and code, copy none of it. The only derived file is
  `tests/fixtures/immich-openapi-subset.json` (test data; regenerate with the script next to it).
- The phone decides "backed up" by comparing its SHA-1 with `AssetV2` rows from `/sync/stream`. Changing row
  shapes, `update_seq` ordering or ack handling in `src/http/sync.rs` can make every phone re-upload everything.
- Placement mirrors `kho_anh_iphone` (`<root>/<YYYY>/<MM>/<name>`, never replace, ` (n)` suffix, journal line
  before the rename, journals in `<root>/.kho-anh-import/`). Keep both crates' rules in step.
- A new route needs: the handler, a line in `ROUTES` of `tests/fixtures/extract-openapi-subset.py` (regenerate the
  fixture), a request in `tests/contract.rs` if it needs a body, and a row in `docs/PROTOCOL.md`.
- Never log passwords, tokens, API keys, cookies or query strings.
- Try it: `cargo run -p kho_anh_server --example serve -- <data dir> <library dir> [port] [bind]` (see the
  example's header), then point the phone app or `immich login http://<host>:<port>/api <key>` at it.

The app embeds it in `kho_anh/src/phone_wifi/` (settings, start/stop, indexing of stored uploads, the hooks that
call `rename_path` / `forget_missing_files`); its tests drive the real server over loopback.

Not yet run against a real iPhone. On the first run check, in this order: login with an `http://` address; the
backup list marks items as backed up after the first sync; a Live Photo lands as `IMG_x.HEIC` + `IMG_x.MOV`; a
second backup run sends nothing (watch `uploadStarted` events); background backup overnight; the app survives the
Mac app being quit and started. Unknown routes the app asks for are logged once each at info level.

Workspace rules: `../CLAUDE.md`. Owner guide (Vietnamese): `docs/HUONG_DAN_IPHONE.md`.
