use super::{SessionError, SessionRecord, SessionStore};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SS_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = SS_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_ss_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn missing_file_returns_empty_without_creating() {
    let root = temp_dir("missing");
    let path = root.join("sessions.json");
    let store = SessionStore::new(&path);

    assert_eq!(store.path(), path.as_path());
    assert!(store.list().unwrap().is_empty());
    assert!(store.get("s1").unwrap().is_none());
    assert!(store.load().unwrap().is_empty());
    assert!(!path.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upsert_list_sorted_and_remove() {
    let root = temp_dir("crud");
    let path = root.join("sessions.json");
    let store = SessionStore::new(&path);

    store
        .upsert(
            "s_old",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/old".into(),
                model: Some("Flash".into()),
                updated_at_unix: 100,
            },
        )
        .unwrap();
    store
        .upsert(
            "s_new",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/new".into(),
                model: Some("Pro".into()),
                updated_at_unix: 200,
            },
        )
        .unwrap();

    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let list = store.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].0, "s_new");
    assert_eq!(list[1].0, "s_old");

    assert!(store.remove("s_old").unwrap());
    assert!(!store.remove("s_missing").unwrap());
    assert_eq!(store.list().unwrap().len(), 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_invalid_id_and_non_gemini_url() {
    let root = temp_dir("invalid");
    let path = root.join("sessions.json");
    let store = SessionStore::new(&path);

    let err1 = store
        .upsert(
            "bad/id",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/1".into(),
                model: None,
                updated_at_unix: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(err1, SessionError::InvalidInput(_)));
    assert!(err1.to_string().contains("invalid session input"));

    let err2 = store
        .upsert(
            "ok_id",
            SessionRecord {
                conversation_url: "https://example.com/app".into(),
                model: None,
                updated_at_unix: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(err2, SessionError::InvalidInput(_)));

    let err3 = store
        .upsert(
            "ok_id",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/1".into(),
                model: Some("   ".into()),
                updated_at_unix: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(err3, SessionError::InvalidInput(_)));
    assert!(!path.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn corrupt_or_unknown_version_is_preserved() {
    let root = temp_dir("corrupt");
    let path = root.join("sessions.json");
    fs::write(&path, b"{not-json").unwrap();
    let store = SessionStore::new(&path);

    let err = store.load().unwrap_err();
    assert!(matches!(err, SessionError::Corrupt(_)));
    assert!(err.to_string().contains("corrupt sessions store"));
    assert_eq!(fs::read(&path).unwrap(), b"{not-json");

    fs::write(&path, br#"{"version":99,"sessions":{}}"#).unwrap();
    let err2 = store
        .upsert(
            "s1",
            SessionRecord {
                conversation_url: "https://gemini.google.com/app/1".into(),
                model: None,
                updated_at_unix: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(err2, SessionError::Corrupt(_)));
    let _ = fs::remove_dir_all(&root);
}
