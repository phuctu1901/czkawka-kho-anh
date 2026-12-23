use rusqlite::Connection;

use crate::error::KhoResult;

/// One entry per schema version; `user_version` holds how many have been applied.
pub(super) const MIGRATIONS: &[&str] = &[
    "
CREATE TABLE assets (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    folder TEXT NOT NULL,
    file_name TEXT NOT NULL,
    stem_key TEXT NOT NULL,
    ext TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'video')),
    width INTEGER NOT NULL DEFAULT 0,
    height INTEGER NOT NULL DEFAULT 0,
    taken_at TEXT,
    date_source TEXT,
    make TEXT,
    model TEXT,
    lens TEXT,
    f_number REAL,
    exposure REAL,
    iso INTEGER,
    focal REAL,
    lat REAL,
    lon REAL,
    duration_ms INTEGER,
    favorite INTEGER NOT NULL DEFAULT 0,
    trashed_at TEXT,
    broken INTEGER NOT NULL DEFAULT 0,
    offline INTEGER NOT NULL DEFAULT 0,
    live_photo_video_id INTEGER,
    hidden_live_video INTEGER NOT NULL DEFAULT 0,
    thumb_ok INTEGER NOT NULL DEFAULT 0,
    faces_done INTEGER NOT NULL DEFAULT 0,
    search_text TEXT NOT NULL DEFAULT ''
);
CREATE INDEX assets_taken_at ON assets (taken_at);
CREATE INDEX assets_live_pair ON assets (folder, stem_key);

CREATE TABLE albums (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    cover_id INTEGER,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE album_assets (
    album_id INTEGER NOT NULL REFERENCES albums (id) ON DELETE CASCADE,
    asset_id INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    added_at TEXT NOT NULL,
    PRIMARY KEY (album_id, asset_id)
) WITHOUT ROWID;
CREATE INDEX album_assets_asset ON album_assets (asset_id);

CREATE TABLE people (
    id INTEGER PRIMARY KEY,
    name TEXT,
    hidden INTEGER NOT NULL DEFAULT 0,
    cover_face_id INTEGER
);
CREATE TABLE faces (
    id INTEGER PRIMARY KEY,
    asset_id INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    person_id INTEGER REFERENCES people (id) ON DELETE SET NULL,
    x1 REAL NOT NULL,
    y1 REAL NOT NULL,
    x2 REAL NOT NULL,
    y2 REAL NOT NULL,
    score REAL NOT NULL,
    embedding BLOB NOT NULL
);
CREATE INDEX faces_asset ON faces (asset_id);
CREATE INDEX faces_person ON faces (person_id);

CREATE TABLE clip_embeddings (
    asset_id INTEGER PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
    embedding BLOB NOT NULL
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
",
    "
DROP TABLE clip_embeddings;
CREATE TABLE clip_embeddings (
    asset_id INTEGER PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
    model TEXT NOT NULL,
    embedding BLOB NOT NULL
);
CREATE INDEX people_hidden ON people (hidden);
",
    // `blake3` is known for files the app imported itself; the size index answers the importer's
    // "is this file already here" lookups without reading the whole table.
    "
ALTER TABLE assets ADD COLUMN blake3 TEXT;
CREATE INDEX assets_blake3 ON assets (blake3) WHERE blake3 IS NOT NULL;
CREATE INDEX assets_size ON assets (size);
",
    // Results of the cleanup tools. Group members and broken items stay stored while an asset is trashed and
    // are filtered when read, so restoring an asset brings its group back. `asset_phash` keeps the perceptual
    // hash with the size and mtime it was computed for. `cleanup_ignored` remembers groups the user dismissed
    // by their members (sorted asset ids), so the same group found again stays hidden.
    "
CREATE TABLE asset_phash (
    asset_id INTEGER PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    algo TEXT NOT NULL,
    hash BLOB NOT NULL
);
CREATE TABLE cleanup_groups (
    id INTEGER PRIMARY KEY,
    tool TEXT NOT NULL CHECK (tool IN ('duplicates', 'similar')),
    size INTEGER NOT NULL DEFAULT 0,
    ignored INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX cleanup_groups_tool ON cleanup_groups (tool);
CREATE TABLE cleanup_group_assets (
    group_id INTEGER NOT NULL REFERENCES cleanup_groups (id) ON DELETE CASCADE,
    asset_id INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    distance INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (group_id, asset_id)
) WITHOUT ROWID;
CREATE INDEX cleanup_group_assets_asset ON cleanup_group_assets (asset_id);
CREATE TABLE cleanup_ignored (
    tool TEXT NOT NULL,
    members TEXT NOT NULL,
    PRIMARY KEY (tool, members)
) WITHOUT ROWID;
CREATE TABLE cleanup_broken (
    asset_id INTEGER PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
    error TEXT NOT NULL,
    good_asset_id INTEGER REFERENCES assets (id) ON DELETE SET NULL,
    matched_by TEXT
);
",
    // Where the folder watcher stopped for each library root: the volume's FSEvents history id and the last
    // event applied to the index (to replay what changed while the app was closed), and when the root was last
    // compared with the index in full (unix seconds).
    "
CREATE TABLE watch_roots (
    root TEXT PRIMARY KEY,
    volume_uuid TEXT,
    event_id INTEGER,
    full_scan_at INTEGER
) WITHOUT ROWID;
",
];

pub fn migrate(conn: &mut Connection) -> KhoResult<()> {
    let applied: usize = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (version, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version + 1)?;
        tx.commit()?;
    }
    Ok(())
}
