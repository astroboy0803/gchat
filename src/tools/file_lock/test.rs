use super::{FileLock, LockError};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static LOCK_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = LOCK_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_fl_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn acquires_blocks_and_releases_lock() {
    let root = temp_dir("mutex");
    let lock_path = root.join("gchat.lock");

    let guard = FileLock::try_acquire(&lock_path).unwrap();
    assert_eq!(
        fs::metadata(&lock_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let err = FileLock::try_acquire(&lock_path)
        .err()
        .expect("expected busy");
    assert!(matches!(err, LockError::Busy(_)));
    assert!(err.to_string().contains("lock busy"));

    drop(guard);

    let guard2 = FileLock::try_acquire(&lock_path).unwrap();
    drop(guard2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn returns_io_error_for_invalid_path() {
    let err = FileLock::try_acquire(Path::new(""))
        .err()
        .expect("expected io err");
    assert!(matches!(err, LockError::Io(_)));
    assert!(err.to_string().contains("lock io error"));
}
