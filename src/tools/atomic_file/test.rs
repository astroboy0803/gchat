use super::{ensure_private_dir, write_private_file};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_af_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn ensures_private_dir_mode_0700() {
    let root = temp_dir("dir");
    let new_dir = root.join("nested/private");
    let loose_dir = root.join("loose");
    fs::create_dir_all(&loose_dir).unwrap();
    fs::set_permissions(&loose_dir, fs::Permissions::from_mode(0o755)).unwrap();

    ensure_private_dir(&new_dir).unwrap();
    ensure_private_dir(&loose_dir).unwrap();

    assert_eq!(
        fs::metadata(&new_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&loose_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_file_path_for_dir() {
    let root = temp_dir("file");
    let file_path = root.join("plain.txt");
    fs::write(&file_path, b"keep-me").unwrap();

    let err = ensure_private_dir(&file_path).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&file_path).unwrap(), b"keep-me");
    assert_eq!(
        ensure_private_dir(Path::new("")).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn writes_atomically_with_0600_and_tightens_existing() {
    let root = temp_dir("write");
    let target = root.join("sessions.json");
    fs::write(&target, b"old").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();

    write_private_file(&target, b"new-content").unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new-content");
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let entries: Vec<_> = fs::read_dir(&root).unwrap().collect();
    assert_eq!(entries.len(), 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_empty_path_without_parent() {
    let err = write_private_file(Path::new(""), b"x").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    let root = temp_dir("symlink");
    let real = root.join("real.txt");
    let link = root.join("link.txt");
    fs::write(&real, b"orig").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err2 = write_private_file(&link, b"hijack").unwrap_err();
    assert_eq!(err2.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::read(&real).unwrap(), b"orig");
    let _ = fs::remove_dir_all(&root);
}
