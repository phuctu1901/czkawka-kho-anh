use super::{Db, NewGroup, schema};
use crate::cleanup::types::{CleanupTool, FinishedAt};

/// A database written before the cleanup tools existed: three migrations applied, with data.
#[test]
fn database_without_cleanup_tables_is_upgraded_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let old = rusqlite::Connection::open(&path).unwrap();
    for sql in schema::MIGRATIONS.iter().take(3) {
        old.execute_batch(sql).unwrap();
    }
    old.pragma_update(None, "user_version", 3).unwrap();
    old.execute_batch(
        "INSERT INTO assets (id, path, folder, file_name, stem_key, ext, size, mtime, kind, favorite, blake3) VALUES \
         (1, '/lib/a.jpg', '/lib', 'a.jpg', 'a', 'jpg', 10, 1, 'image', 1, 'abcd'), \
         (2, '/lib/b.jpg', '/lib', 'b.jpg', 'b', 'jpg', 10, 1, 'image', 0, 'abcd'); \
         INSERT INTO albums (id, name, created_at, updated_at) VALUES (1, 'Trip', 'now', 'now'); \
         INSERT INTO album_assets (album_id, asset_id, added_at) VALUES (1, 2, 'now'); \
         INSERT INTO settings (key, value) VALUES ('roots', '[\"/lib\"]');",
    )
    .unwrap();
    drop(old);

    let db = Db::open(&path).unwrap();
    let version: usize = db
        .with(|conn| Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?))
        .unwrap();
    assert_eq!((version, schema::MIGRATIONS.len()), (4, 4));
    assert_eq!(db.roots().unwrap(), ["/lib"]);
    assert!(db.asset_detail(1).unwrap().summary.favorite);
    assert_eq!(db.list_albums().unwrap()[0].count, 1);
    assert!(db.has_blake3("abcd").unwrap());

    // The new tables work on the old rows and follow them when they are deleted.
    let group = NewGroup {
        size: 10,
        members: vec![(1, 0), (2, 0)],
    };
    db.replace_cleanup_groups(CleanupTool::Duplicates, &[group]).unwrap();
    assert_eq!(db.cleanup_group_totals(CleanupTool::Duplicates).unwrap(), (1, 10));
    assert_eq!(db.cleanup_finished_at().unwrap(), FinishedAt::default());
    db.delete_assets(&[2]).unwrap();
    assert_eq!(db.cleanup_group_totals(CleanupTool::Duplicates).unwrap(), (0, 0));
    let members: i64 = db
        .with(|conn| Ok(conn.query_row("SELECT count(*) FROM cleanup_group_assets", [], |row| row.get(0))?))
        .unwrap();
    assert_eq!(members, 1);
}
