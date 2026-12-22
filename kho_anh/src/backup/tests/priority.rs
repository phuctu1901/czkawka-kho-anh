//! A backup run keeps off the library drive while the user waits for pictures.

use std::{thread, time::Duration};

use super::{setup, wait_for};

#[test]
fn backup_reads_no_library_file_while_interactive_work_is_busy() {
    let s = setup();
    let library = &s.library;
    s.test.write("2022/a.mov", b"first clip");
    s.test.write("2022/b.mov", b"second clip");
    s.test.scan();
    library.backup_set_client("test-client", "test-secret").unwrap();
    library.backup_sign_in().unwrap();
    library.backup_create_key().unwrap();

    library.priority.interactive();
    library.start_backup().unwrap();
    for _ in 0..10 {
        library.priority.interactive();
        thread::sleep(Duration::from_millis(50));
        assert!(library.backup.is_running());
        assert_eq!(s.fake.objects().len(), 0, "the run waits before its first read");
    }
    wait_for("the backup", || !library.backup.status.get().running);
    assert_eq!(s.fake.objects().len(), 2);

    // Stopping ends a run that is being held back.
    s.test.write("2022/c.mov", b"third clip");
    s.test.scan();
    library.priority.interactive();
    library.start_backup().unwrap();
    library.priority.interactive();
    library.stop_backup();
    wait_for("the stopped backup", || !library.backup.status.get().running);
    assert_eq!(s.fake.objects().len(), 2);
}
