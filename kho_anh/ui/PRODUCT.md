# Product

<!-- impeccable:product-schema 1 -->

> Written without an interview. Facts marked **(owner)** come from the owner's brief; facts marked
> **(code)** were read from this repository; facts marked **(inferred)** are conclusions drawn from
> those two and should be corrected by the owner if wrong.

## Platform

web

(A Tauri 2 desktop shell around a WKWebView on macOS. The UI is web code: Svelte 5 + TypeScript + Vite.)

## Users

- One person, the owner of the library. Vietnamese, not a designer, not a developer of this UI. **(owner)**
- Uses the app on a MacBook Pro (M1 Pro), typically in a window between roughly 1100×700 and 1440×900
  or larger, with a trackpad and keyboard. **(owner)**
- The job, most days: open the app, scroll or jump through the timeline, find a photo or a moment,
  look at it full screen, occasionally favourite it, add it to an album, or remove it. **(inferred)**
- The job, some days: bring in new photos from an iPhone, check that the backup is healthy, clean up
  duplicates and broken files, tidy folders. These sessions involve long waits. **(owner)**
- There is no second user, no account, no sharing. **(code)**

## Product Purpose

Kho Ảnh ("photo store") is an offline photo and video library for one family's ~30,000 files. It
gives the browsing experience of a self-hosted photo server (Immich) without the server: a timeline,
a viewer, a map, people, albums, search and memories, plus the maintenance tools the owner used to
need a separate app for. **(owner, code)**

Success is: the owner finds and enjoys photos quickly, always knows what the app is doing, and never
loses a file or a piece of trust because of something the app did. **(inferred)**

## Positioning

- Everything runs on the Mac. Photos are read where they already live; the app keeps an index and
  thumbnails of its own and does not move or change the originals unless the owner explicitly runs
  "Sắp xếp thư mục" (organize folders). **(code)**
- The library drive can be absent. The index and thumbnails stay usable; originals are shown as
  "ngoại tuyến" (offline). **(owner)**
- AI (smart search in Vietnamese, face grouping) runs on-device; photos never leave the machine
  except as encrypted backup to the owner's own Google Drive. **(code)**

## Operating Context

- Library: about 30,000 photos and videos on an external USB SSD (exFAT) that is often unplugged.
  1,084 people were detected. **(owner)**
- Long background jobs, measured on the real library: first index about 12 minutes, thumbnails about
  25 minutes, AI analysis about 60 minutes, backup several hours. The owner leaves these running and
  comes back. **(owner)**
- Job types: library scan (find files, read metadata, thumbnails), AI (model download, model
  preparation, content analysis, faces), iPhone import, backup, restore, cleanup scans (duplicates,
  similar, broken) and organize/undo. Organize is mutually exclusive with scan, import, backup and
  AI. **(code)**
- The backend is a set of Rust crates; the UI talks to it through Tauri commands and events
  (`src/lib/api.ts`). That contract is owned by the backend. **(code)**

## Capabilities and Constraints

Capabilities **(code)**:

- Timeline of all photos grouped by month and day, with a date scrubber; favourites, albums and
  trash use the same timeline.
- Full-screen viewer with zoom, Live Photo and video playback, and an info panel (date and its
  source, file, camera, people, albums, location, backup state).
- Map of geotagged photos, people (name, hide, merge), albums, explore, search (file name, date,
  camera; natural-language descriptions once AI is enabled), "Ngày này năm xưa" memories.
- iPhone import over USB with a plan (what is new, where it goes, free space), progress, history and
  undo per import.
- Encrypted Google Drive backup with a three-step setup (own OAuth client, sign-in, encryption key
  with a one-time recovery code), status dashboard, options, and restore to a folder.
- Cleanup: exact duplicates, similar photos (three strictness levels, side-by-side compare), broken
  photos matched with a good copy, organize folders by date with a previewed plan, history and undo.
- Settings: library folders, scan, AI, light/dark/system theme.

Constraints:

- UI language is Vietnamese; all strings live in `src/lib/i18n/vi.ts`. Code, comments and commits
  are English. **(owner)**
- The command and event contract must not change from the UI side. **(owner)**
- No fake data in production builds. The synthetic backend in `src/dev/` exists only for `pnpm dev`
  with `?fixture` and is excluded from `vite build`. **(owner, code)**
- The webview is WKWebView (Safari engine, build target `safari16`). **(code)**
- Terminology that must stay stable **(code)**: "Thùng rác" is the app's own trash (reversible,
  files untouched); "Thùng rác của macOS" is where files go when the app trash is emptied or an
  import is undone; "ngoại tuyến" means the file's drive is not connected; "Quét" is the library
  scan or a cleanup scan; "Sắp xếp" is the only action that moves files.

Also built **(code)**: the library folders are followed live (new, changed and removed files show
up without a rescan, the sidebar footer says so quietly), skipped cleanup groups can be listed and
brought back, and the backup page shows what is on Drive and downloads the database snapshot as a
file with the steps to take it into use.

## Brand Commitments

- Name: Kho Ảnh. Identity is deliberately close to Immich: indigo primary, pill-shaped navigation,
  justified photo grid, date scrubber on the right. The owner chose this look and it stays. **(owner)**
- Voice: plain, calm Vietnamese addressed to "bạn"; says exactly what will happen to files and how
  to get them back; no exclamation marks, no jargon without an explanation. **(code)**

## Evidence on Hand

- Real measurements of job durations and library size (see Operating Context). **(owner)**
- A dev fixture with 24,000 synthetic assets and scenario switches for iPhone, backup and cleanup
  states (`src/dev/`). It is the only way to render the UI outside the packaged app. **(code)**
- No real photos, testimonials or usage analytics are available to the UI work, and none may be
  invented.

## Product Principles

1. **Safety before speed.** Nothing leaves the library without passing through the app trash;
   anything that deletes or moves files says so in the same words everywhere, asks first, and shows
   the way back.
2. **Never look frozen.** A job that takes minutes or hours is always visible from wherever the
   owner is, with what it is doing, how far it is, and how to stop it.
3. **The photos lead.** On the timeline and in the viewer, the interface steps back; chrome is there
   when reached for.
4. **The drive may be gone.** Being offline is a normal state, explained once and plainly, not an
   error.
5. **Say it in the owner's words.** Vietnamese that a non-technical person reads once and
   understands; technical detail is available but never the headline.

## Accessibility & Inclusion

No formal standard was set by the owner. The working target **(inferred)** is WCAG 2.1 AA for a
desktop keyboard-and-trackpad user: every control reachable and operable by keyboard with a visible
focus ring, labelled icon buttons, text contrast of at least 4.5:1 in both themes, reduced motion
respected, dialogs that trap focus and close on Esc (the recovery-code dialog is the one deliberate
exception: it stays until the owner confirms the code is stored).
