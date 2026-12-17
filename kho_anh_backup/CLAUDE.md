# kho_anh_backup

Client-side encrypted backup of the Kho Ảnh library to Google Drive and restore, no Tauri dependency. Each file becomes one standard age v1 file (X25519) under an opaque name; a remote encrypted manifest maps names back to library paths. The crate never writes into the library.

- Design, remote layout, state machine and the reasons behind them: `docs/ARCHITECTURE.md`. Read it before touching `backup/`, `restore.rs`, `remote.rs` or `drive/upload.rs`.
- Google Cloud steps for the owner (Vietnamese) and the 7-day refresh token trap: `docs/GOOGLE_SETUP.md`.
- Format compatibility is a promise: an object downloaded by hand must decrypt with the stock `age` CLI and the recovery code. `ObjectId` derivation and the manifest wire format are pinned by tests; changing either orphans existing backups.
- Append-only: nothing on Drive is deleted outside `BackupEngine::prune`, except superseded manifests, superseded database snapshots and an upload whose MD5 did not match.
- Never log or print recovery codes, tokens or client secrets. Tests use `MemorySecretStore`; the one Keychain test is `#[ignore]`d and uses its own service name, never `vn.khoanh.app`.
- Tests run against a fake Drive in `tests/integration/fake/` (fault injection: cut uploads and downloads, 5xx, expired tokens, corrupt MD5). Real Google: `examples/drive_smoke.rs` with `KHO_ANH_GOOGLE_CLIENT_ID` / `KHO_ANH_GOOGLE_CLIENT_SECRET`.
- Throughput: `cargo run --release -p kho_anh_backup --example encrypt_bench`.

Workspace rules: `../CLAUDE.md`.
