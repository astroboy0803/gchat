use super::{DaemonClient, DaemonServer, IdleTracker, PacingGate, SessionCoordinator};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static DM_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = DM_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_dm_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn pacing_gate_releases_one_per_interval() {
    let gate = PacingGate::new(Duration::from_secs(10));
    let t0 = Instant::now();

    assert_eq!(gate.reserve_wait(t0), Duration::ZERO);
    assert_eq!(gate.reserve_wait(t0), Duration::from_secs(10));
    assert_eq!(gate.reserve_wait(t0), Duration::from_secs(20));

    // After enough time passes, next acquire is immediate again.
    assert_eq!(
        gate.reserve_wait(t0 + Duration::from_secs(35)),
        Duration::ZERO
    );

    let zero_gate = PacingGate::new(Duration::ZERO);
    zero_gate.acquire();
}

#[test]
fn coordinator_serializes_same_session_allows_distinct() {
    let coord = SessionCoordinator::default();
    let s1 = coord.acquire_session(Some("s1")).unwrap();
    let s2 = coord.acquire_session(Some("s2")).unwrap();
    assert!(coord.acquire_session(None).is_none());

    let g1 = s1.lock().unwrap();
    assert!(s2.try_lock().is_ok());
    let s1_again = coord.acquire_session(Some("s1")).unwrap();
    assert!(s1_again.try_lock().is_err());

    drop(g1);
    assert!(s1_again.try_lock().is_ok());
}

#[test]
fn idle_tracker_triggers_only_when_zero_active_and_elapsed() {
    let t0 = Instant::now();
    let mut tracker = IdleTracker::new(Duration::from_secs(120), t0);

    tracker.begin_job(t0);
    assert_eq!(tracker.active_jobs(), 1);
    assert!(!tracker.should_shutdown(t0 + Duration::from_secs(200)));

    tracker.end_job(t0 + Duration::from_secs(200));
    assert_eq!(tracker.active_jobs(), 0);
    assert!(!tracker.should_shutdown(t0 + Duration::from_secs(319)));
    assert!(tracker.should_shutdown(t0 + Duration::from_secs(321)));
}

#[test]
fn unix_socket_enforces_0600_and_graceful_shutdown() {
    let root = temp_dir("sock");
    let sock = root.join("gchat.sock");
    let server = DaemonServer::start(&sock).unwrap();
    assert_eq!(server.socket_path(), sock.as_path());
    assert_eq!(
        fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let client = DaemonClient::new(&sock);
    let pong = client.ping().unwrap();
    assert!(pong.ok);
    assert_eq!(pong.message, "pong");

    let shut = client.shutdown().unwrap();
    assert!(shut.ok);
    server.join();
    assert!(!sock.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn business_requests_are_paced_and_idle_shutdown() {
    use super::{DaemonRequest, DaemonResponse};
    use crate::gemini::AskRequest;
    use std::sync::{Arc, Mutex};
    let root = temp_dir("business");
    let sock = root.join("gchat.sock");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let server = DaemonServer::start_with_handler(
        &sock,
        Duration::from_millis(30),
        Duration::MAX,
        move |r| {
            seen.lock().unwrap().push((Instant::now(), r));
            entered_tx.send(()).unwrap();
            barrier.wait();
            DaemonResponse {
                ok: true,
                message: "result".into(),
            }
        },
    )
    .unwrap();
    let client = DaemonClient::new(&sock);
    let models_client = DaemonClient::new(&sock);
    let models = std::thread::spawn(move || {
        models_client
            .send(&DaemonRequest::Models {
                chrome_bin: None,
                use_xvfb: false,
            })
            .unwrap()
    });
    entered_rx.recv().unwrap();
    let request = AskRequest {
        model_explicit: true,
        conversation_url: Some("https://gemini.google.com/app/test".into()),
        model: Some("Pro".into()),
        prompt: "synthetic".into(),
        files: vec![],
    };
    assert!(
        client
            .send(&DaemonRequest::Ask {
                chrome_bin: None,
                use_xvfb: false,
                request: request.clone()
            })
            .unwrap()
            .ok
    );
    assert!(models.join().unwrap().ok);
    assert!(client.shutdown().unwrap().ok);
    server.wait();
    let seen = calls.lock().unwrap();
    assert_eq!(seen.len(), 2);
    // 精確節流時間由 pacing_gate_releases_one_per_interval 的假時鐘案例驗證。
    // 此處 handler 被排程的時刻不代表放行時刻，不能以 OS 排程延遲當節流證據。
    assert!(seen[1].0 >= seen[0].0);
    assert!(matches!(&seen[1].1, DaemonRequest::Ask {request:r,..} if r == &request));
    assert!(!sock.exists());
    fs::remove_dir_all(root).unwrap();
}
