# kho_anh_iphone

Imports photos and videos from a USB-connected iPhone into the Kho Ảnh library through Apple's `ImageCaptureCore`
(what Image Capture.app uses); no Tauri dependency, no iOS app. Read-only towards the phone: never add a call that
deletes, renames, uploads to or syncs the device.

- `PhoneSource` (`src/device.rs`) is the seam: `ImageCaptureSource` (`src/macos/`) is the real device,
  `tests/common/mod.rs` has the fake one. Planning, engine and journal are plain Rust and run without hardware.
- `ImageCaptureCore` objects live on the main thread only (`src/macos/main_thread.rs`); other threads reach them
  through closures on the main dispatch queue and the mutex-protected `Shared` state. Read the threading section
  of `docs/ARCHITECTURE.md` before touching `src/macos/`.
- The device layer has NOT been run against a real iPhone yet; `docs/ARCHITECTURE.md` lists what to check.
- Files are placed as `<destination>/<YYYY>/<MM>/<name>`, never replacing anything; every placed file is journaled
  first in `<destination>/.kho-anh-import/<import id>.jsonl`.
- Check with a phone: `cargo run -p kho_anh_iphone --example phone_list -- --wait 30`, then
  `--example phone_import -- --dest <dir> --limit 3`.

Workspace rules: `../CLAUDE.md`. Details: `docs/ARCHITECTURE.md`.
