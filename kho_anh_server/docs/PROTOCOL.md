# Immich wire protocol as implemented by kho_anh_server

Traced from **Immich `v4.0.1`** (commit `276e3c4d6ad2090ae82fbd530a3cef6912ecae1a`, github.com/immich-app/immich):
`open-api/immich-openapi-specs.json`, the mobile app under `mobile/` (Dart plus the iOS Swift runner), the server
controllers and DTOs, and `packages/cli`. Immich is AGPL-3.0; only the protocol was learned, no code was copied.
The one derived artifact in this repository is `tests/fixtures/immich-openapi-subset.json` (test data, attribution
inside the file).

All API paths are under `/api`. Dates are RFC 3339 UTC with milliseconds. Errors are `{"message": "..."}` with an
`X-Correlation-ID` header. Ids are UUID v4 (the spec's pattern rejects other versions).

## What the phone app does, in order

1. **Server address.** The user types a URL; without a scheme the app assumes `https://`, so the owner must type
   `http://`. The iOS app allows plain HTTP (`NSAllowsArbitraryLoads`). It requests `GET /.well-known/immich`
   (no redirects followed) to find the API path, then `GET /api/server/ping` (5 s timeout).
2. **Server info.** `GET /server/version`, `/server/features`, `/server/config`, `/server/media-types`, all
   without credentials. The login page warns when the app's major version is lower than the server's or more than
   one above it. `featureLevel` gates newer behavior (2 passkeys, 3 pending sync reset, 4 album pinning,
   5 resumable uploads); this server reports 4.
3. **Login.** `POST /auth/login {email, password}` answers `201` with `LoginResponseDto` and three cookies
   (`immich_access_token`, `immich_auth_type`, `immich_is_authenticated`). The app keeps the session in its cookie
   store (the iOS runner also writes the cookies itself from `accessToken`) and sends **no** authorization header
   afterwards. It adds `deviceModel` and `deviceType` headers and the user agent `immich-ios/<version>`.
   The change-password screen appears only when `shouldChangePassword && !isAdmin`; this server answers
   `isAdmin: true, shouldChangePassword: false`.
4. **After login and at every launch.** `GET /users/me` and `GET /users/me/preferences` (a `401` logs the app
   out), `POST /auth/validateToken` in the background.
5. **Websocket.** Socket.IO (Engine.IO 4, websocket transport only) at `/api/socket.io/`, authenticated by the
   cookie, reconnecting forever while the app is in the foreground. The server emits `on_server_version` on
   connect and `AssetUploadReadyV2 {asset: SyncAssetV2, exif: SyncAssetExifV1}` for every stored asset with
   visibility `timeline` or `archive`.
6. **Sync.** `POST /sync/stream` with `Accept: application/jsonlines+json` and
   `{types: [...], reset?: bool}`. The answer is one JSON object per line, `{type, data, ack}`, ending with
   `SyncCompleteV1`. The app stores the rows locally and posts the last `ack` of each run of equal types to
   `POST /sync/ack {acks}`; the next stream continues after them. `DELETE /sync/ack {types?}` drops checkpoints
   (the app's own migrations use it). API keys are refused on sync endpoints (`403`), as on Immich.
   **A local item counts as backed up when its SHA-1 (base64, of the original resource bytes) equals the
   `checksum` of an `AssetV2` row whose `ownerId` is the logged-in user.** Nothing else is consulted: no device
   asset ids, no `bulk-upload-check`, no `exist` call.
7. **Upload.** `POST /assets`, `multipart/form-data`:

   | Field | Sent by | Meaning |
   | --- | --- | --- |
   | `assetData` (file) | all | the bytes; the part's file name is the original name in foreground uploads |
   | `filename` | phone, background | original name; the file part is then named after a temporary file |
   | `fileCreatedAt`, `fileModifiedAt` | all | ISO date-times, required |
   | `isFavorite`, `duration` (ms) | all | |
   | `visibility` | phone, CLI | `hidden` for the video half of a Live Photo |
   | `livePhotoVideoId` | phone | asset id of the already uploaded video half |
   | `metadata` | phone | JSON array `[{key: "mobile-app", value: {iCloudId, ...}}]` |
   | `fileSize` | CLI | byte count |
   | `sidecarData` (file) | CLI | XMP sidecar |
   | header `x-immich-checksum` | CLI, immich-go | SHA-1, hex or base64 |

   Answers: `201 {id, status: "created"}`, `200 {id, status: "duplicate"}`. A Live Photo is two uploads: first the
   video (named like the still, `visibility: hidden`), then the still with `livePhotoVideoId`. The foreground
   backup stops its whole run when an upload fails with the exact message `Quota has been exceeded!`; other
   failures are retried or skipped per file. The phone app of this release does not use the resumable `/uploads`
   endpoints.
8. **After uploading.** The iOS app sends `PUT /assets/metadata` for assets whose iCloud id the server does not
   have and expects them back as `AssetMetadataV1` sync rows (otherwise it repeats the call on every resume).
   For an edited photo it may call `GET /assets/{id}` and `POST /stacks`. With "sync albums" on it calls
   `POST /albums` and `PUT /albums/{id}/assets`.
9. **Relaunch / background.** Same cookie, `validateToken`, sync from the stored checkpoints, uploads through the
   iOS background `URLSession` with the same form.

The CLI (`@immich/cli`) and immich-go use an API key (`x-api-key`), `GET /users/me`, `GET /server/media-types`,
`POST /assets/bulk-upload-check` (CLI) or `POST /search/metadata` (immich-go) and the same `POST /assets`.

## Endpoints

"Real" means backed by this server's own state; "stub" is a fixed answer in the spec's shape.

### Without credentials

| Endpoint | Called by / when | Answer | Kind |
| --- | --- | --- | --- |
| `GET /.well-known/immich` | app, on entering the URL | `{"api":{"endpoint":"/api"}}` | real |
| `GET /server/ping` | app, CLI, immich-go | `{"res":"pong"}` | real |
| `GET /server/version` | app before login and before every sync | version of `IMMICH_VERSION`, `featureLevel` 4 | real |
| `GET /server/features` | app, at start and on websocket connect | only `passwordLogin` true | real |
| `GET /server/config` | app, at start | `isInitialized` = an owner exists | real |
| `GET /server/media-types` | app, CLI, immich-go | extension lists of the traced release | real |
| `GET /server/version-history`, `GET /public/config` | web/newer clients | `[]`, fixed config | stub |
| `POST /auth/login` | app | `201` + cookies; `401` wrong, `429` locked out | real |

### With a session cookie/token or an API key

| Endpoint | Called by / when | Answer | Kind |
| --- | --- | --- | --- |
| `POST /auth/validateToken` | app, each launch | `{"authStatus":true}` | real |
| `POST /auth/logout` | app | revokes the session, clears cookies | real |
| `POST /auth/change-password` | app settings | changes the owner password | real |
| `GET /auth/status`, `POST /auth/session/lock` | app (locked folder) | no PIN; `204` | stub |
| `GET /users/me`, `PATCH /users/me` | app, CLI, immich-go | `UserAdminResponseDto` of the owner (patch changes nothing) | real |
| `GET/PATCH /users/me/preferences` | app | fixed preferences, memories/people/tags off | stub |
| `GET /users`, `GET /users/{id}` | app | the owner | real |
| `GET /users/me/onboarding`, `GET /passkeys` | app | onboarded; `[]` | stub |
| `GET /sessions`, `DELETE /sessions/{id}` | app settings | logged-in devices | real |
| `GET/POST /api-keys`, `GET /api-keys/me`, `DELETE /api-keys/{id}` | app settings, CLI | API keys (a key cannot create keys) | real |
| `GET /server/about`, `/server/storage`, `/server/statistics`, `/server/version-check` | app settings, immich-go | version; real volume space; counts | real |
| `POST /assets` | all clients | upload, see above | real |
| `POST /assets/bulk-upload-check` | CLI | `accept` / `reject`+`duplicate` per checksum | real |
| `GET /assets/{id}` | app (edited uploads) | `AssetResponseDto` | real |
| `PUT /assets/metadata`, `GET/PUT /assets/{id}/metadata` | iOS app (iCloud ids) | stored, returned through sync | real |
| `GET /assets/statistics` | app, immich-go | counts | real |
| `POST /sync/stream`, `GET/POST/DELETE /sync/ack` | app | see "Sync" | real |
| `GET /socket.io/` (websocket) | app | see "Websocket" | real |
| `GET/POST /albums`, `GET /albums/{id}`, `PUT /albums/{id}/assets`, `GET /albums/statistics` | app ("sync albums"), CLI `--album` | albums kept in the database only | real |
| `POST /stacks` | app (edited uploads) | a stack-shaped answer, nothing stored | stub |
| `GET /timeline/buckets`, `/timeline/bucket`, `/memories`, `/partners`, `/shared-links`, `/stacks`, `/tags`, `/notifications`, `/activities`, `/duplicates`, `/faces`, `/libraries`, `/map/markers`, `/people`, `/search/*`, `/view/folder*`; `POST /search/*`, `/trash/*` | app pages, immich-go | empty lists / zero counts | stub |

### Deviations from the spec, on purpose

| Endpoint | Answer | Why |
| --- | --- | --- |
| `GET /assets/{id}/thumbnail`, `/original`, `/video/playback`, `GET /users/{id}/profile-image`, `GET /people/{id}/thumbnail` | `404` | browsing from the phone is a non-goal; the app shows placeholders |
| `GET /users/me/license`, `GET /server/license` | `404` | what Immich answers without a license |
| `DELETE /assets` | `400` | the phone must never delete files on the Mac |
| `GET /api-keys/me` with a session | `400` | only meaningful for a key |
| any other route or method | `404 {"message":"Cannot <METHOD> <path>"}` | logged once per route at info level |

Sync rows sent: `AuthUserV2` (or `V1`), `UserV1`, `AssetV2`, `AssetDeleteV1`, `AssetExifV1`, `AssetMetadataV1`,
`AlbumV3` (or `V2`), `AlbumUserV1`, `AlbumToAssetV1`, `SyncCompleteV1`. All other requested types produce no rows.
`AssetV2` carries no thumbhash, no dimensions and no EXIF beyond size and dates: the server never opens the files.

## Bumping the version when the phone app updates

The app only insists that the server's major version is not behind its own by more than the rule in step 2, but
its sync types and upload form follow the server release, so re-trace instead of only raising the number.

1. Clone the new tag: `git clone --depth 1 --branch vX.Y.Z https://github.com/immich-app/immich`.
2. Regenerate the vendored schemas (the script fails loudly on routes or schemas that disappeared):
   `python3 -I tests/fixtures/extract-openapi-subset.py <clone>/open-api/immich-openapi-specs.json vX.Y.Z <commit> tests/fixtures/immich-openapi-subset.json`
3. Set `IMMICH_TAG` and `IMMICH_VERSION` in `src/version.rs` (the only place the version lives) and compare
   `IMAGE_EXTENSIONS`/`VIDEO_EXTENSIONS` with `server/src/utils/mime-types.ts`.
4. `cargo test -p kho_anh_server`: the contract tests hold every answer against the new schemas and name each
   field that changed.
5. Re-read, in the new tag, the places the trace depends on: `mobile/lib/infrastructure/repositories/sync_api.repository.dart`
   and `mobile/lib/domain/services/sync_stream.service.dart` (request types, ack handling), `mobile/lib/services/foreground_upload.service.dart`
   and `background_upload.service.dart` (form fields), `mobile/lib/providers/websocket.provider.dart` (events),
   `server/src/enum.ts` (`SyncRequestType`, `SyncEntityType`; update `ENTITY_TYPES` in `src/http/sync.rs`),
   `server/src/controllers/asset-media.controller.ts`. If the app starts requiring a newer sync type version
   (for example `AssetsV3`), add it in `src/http/sync.rs` and `src/http/wire.rs`.
6. Run the real clients again (`docs/ARCHITECTURE.md`, "Verification") and update the tag at the top of this file.
