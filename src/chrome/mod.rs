use crate::cdp::FdPipeTransport;
use crate::tools::atomic_file::{ensure_private_dir, write_private_file};
use std::fmt;
use std::fs::File;
use std::io::{self, BufReader};
use std::os::unix::io::{FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    MacOs,
    Linux,
}

impl TargetOs {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            TargetOs::MacOs
        } else {
            TargetOs::Linux
        }
    }
}

#[derive(Debug)]
pub enum ChromeError {
    NotFound(String),
    MissingTool(String),
    Io(io::Error),
}

impl fmt::Display for ChromeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChromeError::NotFound(m) => write!(f, "chrome binary not found: {m}"),
            ChromeError::MissingTool(m) => write!(f, "missing required login tool: {m}"),
            ChromeError::Io(e) => write!(f, "chrome io error: {e}"),
        }
    }
}

impl std::error::Error for ChromeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPlan {
    pub use_novnc: bool,
    pub novnc_bind: Option<String>,
    pub chrome_args: Vec<String>,
    pub helper_commands: Vec<Vec<String>>,
}

pub fn resolve_chrome_binary<F>(
    explicit_bin: Option<&Path>,
    env_bin: Option<&str>,
    os: TargetOs,
    exists_fn: F,
) -> Result<PathBuf, ChromeError>
where
    F: Fn(&Path) -> bool,
{
    if let Some(p) = explicit_bin {
        if exists_fn(p) {
            return Ok(p.to_path_buf());
        }
        return Err(ChromeError::NotFound(format!(
            "explicit --chrome-bin does not exist: {}",
            p.display()
        )));
    }
    if let Some(env_p) = env_bin {
        if !env_p.trim().is_empty() {
            let p = PathBuf::from(env_p.trim());
            if exists_fn(&p) {
                return Ok(p);
            }
            return Err(ChromeError::NotFound(format!(
                "GCHAT_CHROME_BIN does not exist: {}",
                p.display()
            )));
        }
    }

    let candidates: &[&str] = match os {
        TargetOs::MacOs => &["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"],
        TargetOs::Linux => &[
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ],
    };

    for c in candidates {
        let p = Path::new(c);
        if exists_fn(p) {
            return Ok(p.to_path_buf());
        }
    }

    Err(ChromeError::NotFound(format!(
        "tried: {}",
        candidates.join(", ")
    )))
}

pub fn prepare_profile_dir(profile_dir: &Path) -> Result<(), ChromeError> {
    ensure_private_dir(profile_dir).map_err(ChromeError::Io)?;
    let default_dir = profile_dir.join("Default");
    let prefs_path = default_dir.join("Preferences");
    if !prefs_path.exists() {
        let prefs =
            br#"{"credentials_enable_service":false,"profile":{"password_manager_enabled":false}}"#;
        write_private_file(&prefs_path, prefs).map_err(ChromeError::Io)?;
    }
    Ok(())
}

pub fn build_headless_args(profile_dir: &Path, use_xvfb: bool) -> Vec<String> {
    let mut args = vec![
        "--remote-debugging-pipe".to_string(),
        format!("--user-data-dir={}", profile_dir.display()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-sync".to_string(),
    ];
    if !use_xvfb {
        args.push("--headless=new".to_string());
    }
    args.push("about:blank".to_string());
    args
}

pub fn build_login_plan(
    profile_dir: &Path,
    os: TargetOs,
    has_display: bool,
    novnc_port: u16,
) -> LoginPlan {
    let chrome_args = vec![
        format!("--user-data-dir={}", profile_dir.display()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-sync".to_string(),
        "https://gemini.google.com/app".to_string(),
    ];

    if os == TargetOs::Linux && !has_display {
        let bind = format!("127.0.0.1:{novnc_port}");
        let helpers = vec![
            vec![
                "Xvfb".to_string(),
                ":99".to_string(),
                "-screen".to_string(),
                "0".to_string(),
                "1280x800x24".to_string(),
            ],
            vec![
                "x11vnc".to_string(),
                "-display".to_string(),
                ":99".to_string(),
                "-listen".to_string(),
                "127.0.0.1".to_string(),
                "-rfbport".to_string(),
                "5900".to_string(),
                "-nopw".to_string(),
                "-forever".to_string(),
            ],
            vec![
                "websockify".to_string(),
                "--web=/usr/share/novnc".to_string(),
                bind.clone(),
                "127.0.0.1:5900".to_string(),
            ],
        ];
        LoginPlan {
            use_novnc: true,
            novnc_bind: Some(bind),
            chrome_args,
            helper_commands: helpers,
        }
    } else {
        LoginPlan {
            use_novnc: false,
            novnc_bind: None,
            chrome_args,
            helper_commands: Vec::new(),
        }
    }
}

pub struct ChromeProcess {
    child: Child,
    pgid: i32,
    shut_down: bool,
}

impl ChromeProcess {
    pub fn spawn_pipe_command(
        program: &Path,
        args: &[String],
    ) -> Result<(Self, FdPipeTransport), ChromeError> {
        let (in_read, in_write) = create_pipe().map_err(ChromeError::Io)?;
        let (out_read, out_write) = create_pipe().map_err(ChromeError::Io)?;

        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        unsafe {
            cmd.pre_exec(move || remap_child_fds(in_read, out_write));
        }

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                unsafe {
                    libc::close(in_read);
                    libc::close(in_write);
                    libc::close(out_read);
                    libc::close(out_write);
                }
                return Err(ChromeError::Io(e));
            }
        };

        unsafe {
            libc::close(in_read);
            libc::close(out_write);
        }

        let writer = unsafe { File::from_raw_fd(in_write) };
        let reader = BufReader::new(unsafe { File::from_raw_fd(out_read) });
        let pgid = child.id() as i32;

        Ok((
            Self {
                child,
                pgid,
                shut_down: false,
            },
            FdPipeTransport::new(writer.into(), reader.into_inner().into())
                .map_err(ChromeError::Io)?,
        ))
    }

    pub fn shutdown(&mut self, grace: Duration) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;

        unsafe {
            let _ = libc::kill(-self.pgid, libc::SIGTERM);
        }
        let deadline = Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                _ => break,
            }
        }
        unsafe {
            let _ = libc::kill(-self.pgid, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

impl Drop for ChromeProcess {
    fn drop(&mut self) {
        self.shutdown(Duration::from_millis(500));
    }
}

fn create_pipe() -> io::Result<(RawFd, RawFd)> {
    let mut fds = [0 as RawFd; 2];
    let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    for fd in fds {
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    Ok((fds[0], fds[1]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FdMoveStep {
    DupAboveFive(RawFd),
    Dup2(RawFd, RawFd),
    ClearCloexec(RawFd),
    Close(RawFd),
}

pub fn plan_fd_remap(in_read: RawFd, out_write: RawFd) -> Vec<FdMoveStep> {
    let mut steps = Vec::new();
    let mut r = in_read;
    let mut w = out_write;
    if r == 3 || r == 4 {
        steps.push(FdMoveStep::DupAboveFive(r));
        r = 5;
    }
    if w == 3 || w == 4 {
        steps.push(FdMoveStep::DupAboveFive(w));
        w = 6;
    }
    steps.push(FdMoveStep::Dup2(r, 3));
    steps.push(FdMoveStep::Dup2(w, 4));
    steps.push(FdMoveStep::ClearCloexec(3));
    steps.push(FdMoveStep::ClearCloexec(4));
    steps.push(FdMoveStep::Close(r));
    steps.push(FdMoveStep::Close(w));
    steps
}

unsafe fn remap_child_fds(mut r: RawFd, mut w: RawFd) -> io::Result<()> {
    if libc::setpgid(0, 0) != 0 {
        return Err(io::Error::last_os_error());
    }
    for fd in [&mut r, &mut w] {
        if *fd == 3 || *fd == 4 {
            let m = libc::fcntl(*fd, libc::F_DUPFD, 5);
            if m < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::close(*fd);
            *fd = m;
        }
    }
    if libc::dup2(r, 3) < 0 || libc::dup2(w, 4) < 0 {
        return Err(io::Error::last_os_error());
    }
    libc::fcntl(3, libc::F_SETFD, 0);
    libc::fcntl(4, libc::F_SETFD, 0);
    libc::close(r);
    libc::close(w);
    Ok(())
}

#[cfg(test)]
mod test;
