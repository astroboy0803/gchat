use super::{
    build_headless_args, build_login_plan, prepare_profile_dir, resolve_chrome_binary, ChromeError,
    ChromeProcess, TargetOs,
};
use crate::cdp::CdpTransport;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static CH_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = CH_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("gchat_ch_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn resolves_chrome_binary_by_priority_without_silent_fallback() {
    let exists = |p: &Path| {
        p == Path::new("/custom/chrome")
            || p == Path::new("/env/chrome")
            || p == Path::new("/usr/bin/google-chrome")
    };

    assert_eq!(
        resolve_chrome_binary(
            Some(Path::new("/custom/chrome")),
            Some("/env/chrome"),
            TargetOs::Linux,
            exists,
        )
        .unwrap(),
        PathBuf::from("/custom/chrome")
    );

    let err_explicit = resolve_chrome_binary(
        Some(Path::new("/missing/chrome")),
        Some("/env/chrome"),
        TargetOs::Linux,
        exists,
    )
    .unwrap_err();
    assert!(matches!(err_explicit, ChromeError::NotFound(_)));
    assert!(err_explicit.to_string().contains("--chrome-bin"));

    assert_eq!(
        resolve_chrome_binary(None, Some("/env/chrome"), TargetOs::Linux, exists).unwrap(),
        PathBuf::from("/env/chrome")
    );

    assert_eq!(
        resolve_chrome_binary(None, None, TargetOs::Linux, exists).unwrap(),
        PathBuf::from("/usr/bin/google-chrome")
    );

    let err_env = resolve_chrome_binary(None, Some("/missing/env"), TargetOs::Linux, exists)
        .unwrap_err();
    assert!(matches!(err_env, ChromeError::NotFound(_)));
    assert!(err_env.to_string().contains("GCHAT_CHROME_BIN"));

    let _cur = TargetOs::current();
    assert!(ChromeError::MissingTool("xvfb".into())
        .to_string()
        .contains("xvfb"));
    assert!(ChromeError::Io(std::io::Error::new(
        std::io::ErrorKind::Other,
        "io"
    ))
    .to_string()
    .contains("io"));

    let err_none = resolve_chrome_binary(None, None, TargetOs::MacOs, |_| false).unwrap_err();
    assert!(matches!(err_none, ChromeError::NotFound(_)));
}

#[test]
fn headless_args_enforce_pipe_and_forbid_tcp_port() {
    let root = temp_dir("profile");
    let profile = root.join("profile");
    prepare_profile_dir(&profile).unwrap();
    assert_eq!(fs::metadata(&profile).unwrap().permissions().mode() & 0o777, 0o700);
    let prefs = fs::read_to_string(profile.join("Default/Preferences")).unwrap();
    assert!(prefs.contains("password_manager_enabled"));

    let headless = build_headless_args(&profile, false);
    assert!(headless.contains(&"--remote-debugging-pipe".to_string()));
    assert!(headless.contains(&"--headless=new".to_string()));
    assert!(headless.iter().all(|a| !a.contains("--remote-debugging-port")));
    assert!(headless.iter().all(|a| !a.contains("--password-store=basic")));

    let xvfb = build_headless_args(&profile, true);
    assert!(xvfb.contains(&"--remote-debugging-pipe".to_string()));
    assert!(!xvfb.contains(&"--headless=new".to_string()));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn linux_login_plan_binds_loopback_only_without_pipe() {
    let profile = Path::new("/tmp/gchat-profile");
    let linux_plan = build_login_plan(profile, TargetOs::Linux, false, 6080);
    assert!(linux_plan.use_novnc);
    assert_eq!(linux_plan.novnc_bind.as_deref(), Some("127.0.0.1:6080"));
    assert!(linux_plan
        .chrome_args
        .iter()
        .all(|a| !a.contains("--remote-debugging-pipe")));
    assert!(linux_plan
        .helper_commands
        .iter()
        .flatten()
        .all(|a| !a.contains("0.0.0.0")));

    let mac_plan = build_login_plan(profile, TargetOs::MacOs, true, 6080);
    assert!(!mac_plan.use_novnc);
    assert!(mac_plan.helper_commands.is_empty());
}

#[test]
fn spawn_pipe_exchanges_fd3_fd4_and_cleans_up_child() {
    // Use standard POSIX /bin/sh to read one NUL-terminated message from FD 3 and echo a JSON reply to FD 4.
    let script = "IFS= read -r -d '' msg <&3; printf '{\"echo\":true}\\0' >&4";
    let args = vec!["-c".to_string(), script.to_string()];
    let (mut proc_guard, mut transport) =
        ChromeProcess::spawn_pipe_command(Path::new("/bin/sh"), &args).unwrap();

    transport.send_frame("{\"id\":1}").unwrap();
    let reply = transport
        .recv_frame(Instant::now() + Duration::from_secs(3))
        .unwrap();
    assert_eq!(reply, "{\"echo\":true}");
    proc_guard.shutdown(Duration::from_millis(500));
    proc_guard.shutdown(Duration::from_millis(50));

    // Spawn failure path cleans up pipe FDs and returns ChromeError::Io
    let err_spawn =
        ChromeProcess::spawn_pipe_command(Path::new("/nonexistent/binary/gchat"), &[]);
    assert!(matches!(err_spawn, Err(ChromeError::Io(_))));

    // Child ignoring SIGTERM triggers forced SIGKILL fallback cleanly
    let stubborn_args = vec![
        "-c".to_string(),
        "trap '' TERM; sleep 5".to_string(),
    ];
    let (mut stubborn, _t2) =
        ChromeProcess::spawn_pipe_command(Path::new("/bin/sh"), &stubborn_args).unwrap();
    stubborn.shutdown(Duration::from_millis(40));

    // Also verify Drop cleans up child without explicit shutdown
    let (auto_drop, _t3) =
        ChromeProcess::spawn_pipe_command(Path::new("/bin/sh"), &vec!["-c".into(), "sleep 5".into()])
            .unwrap();
    drop(auto_drop);

    // Verify collision-safe FD remap plan & move_if_collides on non-colliding FD
    let steps = super::plan_fd_remap(3, 4);
    assert!(steps.contains(&super::FdMoveStep::DupAboveFive(3)));
    assert!(steps.contains(&super::FdMoveStep::DupAboveFive(4)));
    assert!(steps.contains(&super::FdMoveStep::ClearCloexec(3)));
    assert!(steps.contains(&super::FdMoveStep::ClearCloexec(4)));
    let steps_clean = super::plan_fd_remap(7, 8);
    assert!(!steps_clean.contains(&super::FdMoveStep::DupAboveFive(7)));

    // Verify prepare_profile_dir idempotency when Preferences already exists
    let root2 = temp_dir("idemp");
    let p2 = root2.join("profile");
    prepare_profile_dir(&p2).unwrap();
    prepare_profile_dir(&p2).unwrap();
    let _ = fs::remove_dir_all(&root2);
}
