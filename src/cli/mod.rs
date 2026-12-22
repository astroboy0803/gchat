use crate::cdp::{CdpClient, FdPipeTransport, SharedPipeTransport};
use crate::chrome::{
    build_headless_args, build_login_plan, prepare_profile_dir, resolve_chrome_binary,
    ChromeProcess, TargetOs,
};
use crate::daemon::{DaemonClient, DaemonRequest, DaemonResponse, DaemonServer};
use crate::gemini::{AskRequest, AskResponse, GeminiError, GeminiPage, ModelInfo};
use crate::session::{SessionRecord, SessionStore};
use crate::tools::atomic_file::ensure_private_dir;
use crate::tools::file_lock::{FileLock, LockError};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

pub mod exit_code {
    pub const OK: i32 = 0;
    pub const GENERAL_ERROR: i32 = 1;
    pub const INVALID_INPUT: i32 = 2;
    pub const LOCK_BUSY: i32 = 3;
    pub const AUTH_REQUIRED: i32 = 4;
    pub const RATE_LIMITED: i32 = 5;
    pub const MODEL_UNAVAILABLE: i32 = 6;
    pub const TIMEOUT: i32 = 7;
    pub const MODEL_DRIFT: i32 = 8;
}

#[derive(Debug, Parser)]
#[command(
    name = "gchat",
    version,
    about = "Minimal Rust CLI for gemini.google.com via official Chrome CDP pipe"
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,

    #[arg(long, global = true)]
    pub chrome_bin: Option<PathBuf>,

    #[arg(long, global = true, default_value_t = false)]
    pub xvfb: bool,

    #[arg(long, global = true, default_value_t = 10)]
    pub min_interval_secs: u64,

    #[arg(long, global = true, default_value_t = 120)]
    pub idle_secs: u64,

    #[arg(long, global = true, default_value_t = false)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    Login {
        #[arg(long, default_value_t = 6080)]
        novnc_port: u16,
    },
    Models,
    Ask {
        #[arg(long)]
        session: Option<String>,
        #[arg(long, default_value_t = false)]
        once: bool,
        #[arg(long)]
        model: Option<String>,
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        prompt_stdin: bool,
        prompt: Option<String>,
    },
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum SessionsAction {
    List,
    Remove { id: String },
}

pub trait Backend {
    fn coordinates_requests(&self) -> bool {
        false
    }
    fn configure(&mut self, _min_interval: u64, _idle: u64) {}
    fn login(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        novnc_port: u16,
    ) -> Result<String, GeminiError>;
    fn list_models(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError>;
    fn ask(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError>;
}

fn attach_page<T: crate::cdp::CdpTransport>(cdp: &mut CdpClient<T>) -> Result<String, GeminiError> {
    use serde_json::json;
    let timeout = std::time::Duration::from_secs(30);
    let targets = cdp.call("Target.getTargets", json!({}), None, timeout)?;
    let target = targets
        .get("targetInfos")
        .and_then(|v| v.as_array())
        .and_then(|items| items.iter().find(|v| v["type"] == "page"))
        .and_then(|v| v["targetId"].as_str())
        .map(str::to_owned);
    let target = match target {
        Some(id) => id,
        None => cdp
            .call(
                "Target.createTarget",
                json!({"url":"about:blank"}),
                None,
                timeout,
            )?
            .get("targetId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| GeminiError::Protocol("missing targetId".into()))?
            .to_owned(),
    };
    attach_target(cdp, &target)
}

fn attach_target<T: crate::cdp::CdpTransport>(
    cdp: &mut CdpClient<T>,
    target: &str,
) -> Result<String, GeminiError> {
    use serde_json::json;
    cdp.call(
        "Target.attachToTarget",
        json!({"targetId":target,"flatten":true}),
        None,
        std::time::Duration::from_secs(30),
    )?
    .get("sessionId")
    .and_then(|v| v.as_str())
    .map(str::to_owned)
    .ok_or_else(|| GeminiError::Protocol("missing target sessionId".into()))
}

type PagePipe = SharedPipeTransport<FdPipeTransport>;

#[derive(Default)]
struct DirectChromeBackend {
    browser: std::sync::Mutex<Option<(ChromeProcess, PagePipe)>>,
}

impl DirectChromeBackend {
    fn with_page<R>(
        &self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        operation: impl FnOnce(&mut GeminiPage<PagePipe>) -> Result<R, GeminiError>,
    ) -> Result<R, GeminiError> {
        let mut browser = self.browser.lock().unwrap();
        let first = browser.is_none();
        if first {
            let profile = data_dir.join("profile");
            prepare_profile_dir(&profile).map_err(|e| GeminiError::Protocol(e.to_string()))?;
            let env_bin = std::env::var("GCHAT_CHROME_BIN").ok();
            let bin =
                resolve_chrome_binary(chrome_bin, env_bin.as_deref(), TargetOs::current(), |p| {
                    p.exists()
                })
                .map_err(|e| GeminiError::Protocol(e.to_string()))?;
            let (process, transport) =
                ChromeProcess::spawn_pipe_command(&bin, &build_headless_args(&profile, use_xvfb))
                    .map_err(|e| GeminiError::Protocol(e.to_string()))?;
            *browser = Some((process, SharedPipeTransport::new(transport)));
        }
        let mut cdp = CdpClient::new(browser.as_ref().unwrap().1.fork());
        let sid = if first {
            attach_page(&mut cdp)?
        } else {
            let target = cdp.call(
                "Target.createTarget",
                serde_json::json!({"url":"about:blank"}),
                None,
                std::time::Duration::from_secs(30),
            )?;
            let target = target["targetId"]
                .as_str()
                .ok_or_else(|| GeminiError::Protocol("missing targetId".into()))?;
            attach_target(&mut cdp, target)?
        };
        drop(browser);
        let mut page = GeminiPage::new(cdp).with_target_session(sid.clone());
        let result = operation(&mut page);
        let mut cdp = page.into_client();
        let _ = cdp.call(
            "Page.close",
            serde_json::json!({}),
            Some(&sid),
            std::time::Duration::from_secs(3),
        );
        result
    }
}

impl Backend for DirectChromeBackend {
    fn login(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        novnc_port: u16,
    ) -> Result<String, GeminiError> {
        let profile = data_dir.join("profile");
        prepare_profile_dir(&profile).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let env_bin = std::env::var("GCHAT_CHROME_BIN").ok();
        let bin = resolve_chrome_binary(chrome_bin, env_bin.as_deref(), TargetOs::current(), |p| {
            p.exists()
        })
        .map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let has_display = std::env::var("DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let plan = build_login_plan(&profile, TargetOs::current(), has_display, novnc_port);
        if plan.use_novnc {
            Ok(format!(
                "login plan ready (linux noVNC on {}): bin={}",
                plan.novnc_bind.unwrap_or_default(),
                bin.display()
            ))
        } else {
            let mut child = std::process::Command::new(&bin)
                .args(&plan.chrome_args)
                .spawn()
                .map_err(|e| GeminiError::Protocol(e.to_string()))?;
            let _ = child.wait();
            Ok(format!("login completed for {}", profile.display()))
        }
    }

    fn list_models(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError> {
        self.with_page(data_dir, chrome_bin, use_xvfb, |page| page.list_models())
    }

    fn ask(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError> {
        self.with_page(data_dir, chrome_bin, use_xvfb, |page| page.ask(req))
    }
}

/// CLI 前端；業務透過短命背景程序統一協調。
pub struct ChromeBackend {
    min_interval: u64,
    idle: u64,
}

impl Default for ChromeBackend {
    fn default() -> Self {
        Self {
            min_interval: 10,
            idle: 120,
        }
    }
}

fn wire_response<T: Serialize>(result: Result<T, GeminiError>) -> DaemonResponse {
    let result = result.map_err(|e| match e {
        GeminiError::Cdp(_) => GeminiError::Protocol(e.to_string()),
        other => other,
    });
    DaemonResponse {
        ok: result.is_ok(),
        message: serde_json::to_string(&result).unwrap(),
    }
}

fn serve_daemon(data_dir: &Path, min: u64, idle: u64) -> Result<(), GeminiError> {
    let _lock = FileLock::try_acquire(&data_dir.join("daemon.lock"))
        .map_err(|e| GeminiError::Protocol(e.to_string()))?;
    let backend = DirectChromeBackend::default();
    let data = data_dir.to_path_buf();
    let server = DaemonServer::start_with_handler(
        data_dir.join("gchat.sock"),
        std::time::Duration::from_secs(min),
        std::time::Duration::from_secs(idle),
        move |req| match req {
            DaemonRequest::Models {
                chrome_bin,
                use_xvfb,
            } => wire_response(
                backend.with_page(&data, chrome_bin.as_deref(), use_xvfb, |p| p.list_models()),
            ),
            DaemonRequest::Ask {
                chrome_bin,
                use_xvfb,
                request,
            } => wire_response(
                backend.with_page(&data, chrome_bin.as_deref(), use_xvfb, |p| p.ask(request)),
            ),
            _ => DaemonResponse {
                ok: false,
                message: "unexpected control request".into(),
            },
        },
    )
    .map_err(|e| GeminiError::Protocol(e.to_string()))?;
    server.wait();
    Ok(())
}

impl ChromeBackend {
    fn request<T: serde::de::DeserializeOwned>(
        &self,
        data_dir: &Path,
        req: DaemonRequest,
    ) -> Result<T, GeminiError> {
        let client = DaemonClient::new(data_dir.join("gchat.sock"));
        // Ping 不送業務，只有連線失敗才允許啟動；已送出的 Ask 絕不重送。
        if client.ping().is_err() {
            ensure_private_dir(data_dir).map_err(|e| GeminiError::Protocol(e.to_string()))?;
            std::process::Command::new(
                std::env::current_exe().map_err(|e| GeminiError::Protocol(e.to_string()))?,
            )
            .arg("--gchat-daemon")
            .arg(data_dir)
            .arg(self.min_interval.to_string())
            .arg(self.idle.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| GeminiError::Protocol(e.to_string()))?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while client.ping().is_err() {
                if std::time::Instant::now() >= deadline {
                    if matches!(
                        FileLock::try_acquire(&data_dir.join("daemon.lock")),
                        Err(LockError::Busy(_))
                    ) {
                        return Err(GeminiError::Protocol("LOCK_BUSY: profile in use".into()));
                    }
                    return Err(GeminiError::Protocol("daemon startup timed out".into()));
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        let known_url = match &req {
            DaemonRequest::Ask { request, .. } => {
                request.conversation_url.clone().unwrap_or_default()
            }
            _ => String::new(),
        };
        let response = client
            .send(&req)
            .map_err(|e| GeminiError::UncertainResult {
                reason: format!("daemon connection failed; do not resend: {e}"),
                conversation_url: known_url,
            })?;
        serde_json::from_str::<Result<T, GeminiError>>(&response.message)
            .map_err(|e| GeminiError::Protocol(format!("invalid daemon response: {e}")))?
    }
}

impl Backend for ChromeBackend {
    fn coordinates_requests(&self) -> bool {
        true
    }
    fn configure(&mut self, min: u64, idle: u64) {
        self.min_interval = min;
        self.idle = idle;
    }
    fn login(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        port: u16,
    ) -> Result<String, GeminiError> {
        let _profile_lock = FileLock::try_acquire(&data_dir.join("daemon.lock")).map_err(|e| {
            GeminiError::Protocol(match e {
                LockError::Busy(_) => "LOCK_BUSY: profile in use".into(),
                other => other.to_string(),
            })
        })?;
        DirectChromeBackend::default().login(data_dir, chrome_bin, port)
    }
    fn list_models(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError> {
        self.request(
            data_dir,
            DaemonRequest::Models {
                chrome_bin: chrome_bin.map(Path::to_path_buf),
                use_xvfb,
            },
        )
    }
    fn ask(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        request: AskRequest,
    ) -> Result<AskResponse, GeminiError> {
        self.request(
            data_dir,
            DaemonRequest::Ask {
                chrome_bin: chrome_bin.map(Path::to_path_buf),
                use_xvfb,
                request,
            },
        )
    }
}

#[derive(Debug, Serialize)]
struct AskJsonOutput {
    session_id: Option<String>,
    model: String,
    conversation_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    out_path: Option<String>,
    warnings: Vec<String>,
}

pub fn run_from_env() -> i32 {
    run_process_args(std::env::args().collect())
}

fn run_process_args(args: Vec<String>) -> i32 {
    if args.get(1).map(String::as_str) == Some("--gchat-daemon") {
        return match (
            args.get(2),
            args.get(3).and_then(|s| s.parse().ok()),
            args.get(4).and_then(|s| s.parse().ok()),
        ) {
            (Some(data), Some(min), Some(idle)) => match serve_daemon(Path::new(data), min, idle) {
                Ok(()) => exit_code::OK,
                Err(e) => {
                    eprintln!("{e}");
                    exit_code::GENERAL_ERROR
                }
            },
            _ => exit_code::INVALID_INPUT,
        };
    }
    let mut backend = ChromeBackend::default();
    let mut stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    run_with_backend(&args, &mut backend, &mut stdin, &mut stdout, &mut stderr)
}

pub fn run_with_backend<B, R, W1, W2>(
    args: &[String],
    backend: &mut B,
    stdin: &mut R,
    stdout: &mut W1,
    stderr: &mut W2,
) -> i32
where
    B: Backend,
    R: Read,
    W1: Write,
    W2: Write,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            let _ = write!(stderr, "{e}");
            return if e.exit_code() == 0 {
                exit_code::OK
            } else {
                exit_code::INVALID_INPUT
            };
        }
    };

    backend.configure(cli.min_interval_secs, cli.idle_secs);
    let data_dir = resolve_data_dir(cli.data_dir.as_deref());
    let sessions_path = data_dir.join("sessions.json");
    let store = SessionStore::new(&sessions_path);

    match cli.command {
        Commands::Sessions { action } => match action {
            SessionsAction::List => match store.list() {
                Ok(items) => {
                    if cli.json {
                        let _ = writeln!(stdout, "{}", serde_json::to_string(&items).unwrap());
                    } else {
                        for (id, rec) in items {
                            let model = rec.model.unwrap_or_else(|| "-".into());
                            let _ = writeln!(stdout, "{id}\t{model}\t{}", rec.conversation_url);
                        }
                    }
                    exit_code::OK
                }
                Err(e) => {
                    let _ = writeln!(stderr, "{e}");
                    exit_code::GENERAL_ERROR
                }
            },
            SessionsAction::Remove { id } => {
                let _lock = match acquire_data_lock(&data_dir, stderr) {
                    Ok(l) => l,
                    Err(code) => return code,
                };
                match store.remove(&id) {
                    Ok(true) => {
                        let _ = writeln!(stdout, "removed {id}");
                        exit_code::OK
                    }
                    Ok(false) => {
                        let _ = writeln!(stderr, "session not found: {id}");
                        exit_code::INVALID_INPUT
                    }
                    Err(e) => {
                        let _ = writeln!(stderr, "{e}");
                        exit_code::GENERAL_ERROR
                    }
                }
            }
        },
        Commands::Login { novnc_port } => {
            let _lock = match acquire_data_lock(&data_dir, stderr) {
                Ok(l) => l,
                Err(code) => return code,
            };
            match backend.login(&data_dir, cli.chrome_bin.as_deref(), novnc_port) {
                Ok(msg) => {
                    let _ = writeln!(stdout, "{msg}");
                    exit_code::OK
                }
                Err(e) => map_gemini_error(e, stderr),
            }
        }
        Commands::Models => {
            let _lock = match if backend.coordinates_requests() {
                Ok(None)
            } else {
                acquire_data_lock(&data_dir, stderr).map(Some)
            } {
                Ok(l) => l,
                Err(code) => return code,
            };
            match backend.list_models(&data_dir, cli.chrome_bin.as_deref(), cli.xvfb) {
                Ok(models) => {
                    if cli.json {
                        let _ = writeln!(stdout, "{}", serde_json::to_string(&models).unwrap());
                    } else {
                        for m in models {
                            let mark = if m.selected { "*" } else { " " };
                            let avail = if m.available {
                                "available"
                            } else {
                                "unavailable"
                            };
                            let _ = writeln!(stdout, "{mark}\t{}\t{avail}", m.name);
                        }
                    }
                    exit_code::OK
                }
                Err(e) => map_gemini_error(e, stderr),
            }
        }
        Commands::Ask {
            session,
            once,
            model,
            files,
            out,
            prompt_stdin,
            prompt,
        } => {
            if once && session.is_some() {
                let _ = writeln!(stderr, "--once and --session are mutually exclusive");
                return exit_code::INVALID_INPUT;
            }
            if prompt_stdin && prompt.is_some() {
                let _ = writeln!(
                    stderr,
                    "provide either <prompt> or --prompt-stdin, not both"
                );
                return exit_code::INVALID_INPUT;
            }
            let prompt_text = if prompt_stdin {
                let mut buf = String::new();
                if let Err(e) = stdin.read_to_string(&mut buf) {
                    let _ = writeln!(stderr, "failed to read stdin: {e}");
                    return exit_code::GENERAL_ERROR;
                }
                buf
            } else if let Some(p) = prompt {
                p
            } else {
                let _ = writeln!(
                    stderr,
                    "prompt is required (pass <prompt> or --prompt-stdin)"
                );
                return exit_code::INVALID_INPUT;
            };
            if prompt_text.trim().is_empty() {
                let _ = writeln!(stderr, "prompt must not be empty");
                return exit_code::INVALID_INPUT;
            }

            if ensure_private_dir(&data_dir).is_err() {
                let _ = writeln!(
                    stderr,
                    "failed to initialize data dir: {}",
                    data_dir.display()
                );
                return exit_code::GENERAL_ERROR;
            }

            for f in &files {
                if !f.exists() {
                    let _ = writeln!(stderr, "attachment not found: {}", f.display());
                    return exit_code::INVALID_INPUT;
                }
                if is_inside_dir(f, &data_dir) {
                    let _ = writeln!(
                        stderr,
                        "refusing to attach file inside data-dir: {}",
                        f.display()
                    );
                    return exit_code::INVALID_INPUT;
                }
            }
            if let Some(ref out_p) = out {
                if fs::symlink_metadata(out_p)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                    || is_inside_dir(out_p, &data_dir)
                {
                    let _ = writeln!(
                        stderr,
                        "refusing to write --out inside data-dir: {}",
                        out_p.display()
                    );
                    return exit_code::INVALID_INPUT;
                }
            }

            let existing = if let Some(ref sid) = session {
                match store.get(sid) {
                    Ok(Some(rec)) => Some(rec),
                    Ok(None) => {
                        let _ = writeln!(stderr, "unknown session: {sid}");
                        return exit_code::INVALID_INPUT;
                    }
                    Err(e) => {
                        let _ = writeln!(stderr, "{e}");
                        return exit_code::GENERAL_ERROR;
                    }
                }
            } else {
                None
            };

            let _lock = match if backend.coordinates_requests() {
                Ok(None)
            } else {
                acquire_data_lock(&data_dir, stderr).map(Some)
            } {
                Ok(l) => l,
                Err(code) => return code,
            };

            let model_explicit = model.is_some();
            let effective_model = model.or_else(|| existing.as_ref().and_then(|r| r.model.clone()));
            let req = AskRequest {
                model_explicit,
                conversation_url: existing.as_ref().map(|r| r.conversation_url.clone()),
                model: effective_model,
                prompt: prompt_text,
                files,
            };

            let resp = match backend.ask(&data_dir, cli.chrome_bin.as_deref(), cli.xvfb, req) {
                Ok(r) => r,
                Err(e) => return map_gemini_error(e, stderr),
            };

            let _save_lock = if !once && backend.coordinates_requests() {
                match acquire_data_lock(&data_dir, stderr) {
                    Ok(lock) => Some(lock),
                    Err(code) => {
                        let _ = writeln!(
                            stderr,
                            "session persistence failed: submitted=true url={}",
                            resp.conversation_url
                        );
                        return code;
                    }
                }
            } else {
                None
            };
            let saved_session_id = if once {
                None
            } else {
                let sid = session.unwrap_or_else(generate_session_id);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                if let Err(e) = store.upsert(
                    &sid,
                    SessionRecord {
                        conversation_url: resp.conversation_url.clone(),
                        model: Some(resp.active_model.clone()),
                        updated_at_unix: now,
                    },
                ) {
                    let _ = writeln!(
                        stderr,
                        "failed to persist session (submitted=true url={}): {e}",
                        resp.conversation_url
                    );
                    return exit_code::GENERAL_ERROR;
                }
                Some(sid)
            };

            drop(_save_lock);
            let out_path_str = if let Some(ref out_p) = out {
                if let Err(e) = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(out_p)
                    .and_then(|mut f| f.write_all(resp.text.as_bytes()))
                {
                    let _ = writeln!(
                        stderr,
                        "failed to write --out (submitted=true url={}): {e}",
                        resp.conversation_url
                    );
                    return exit_code::GENERAL_ERROR;
                }
                Some(out_p.display().to_string())
            } else {
                None
            };

            if cli.json {
                let payload = AskJsonOutput {
                    session_id: saved_session_id,
                    model: resp.active_model,
                    conversation_url: resp.conversation_url,
                    text: if out_path_str.is_some() {
                        None
                    } else {
                        Some(resp.text)
                    },
                    out_path: out_path_str,
                    warnings: resp.warnings,
                };
                let _ = writeln!(stdout, "{}", serde_json::to_string(&payload).unwrap());
            } else {
                if let Some(ref p) = out_path_str {
                    let _ = writeln!(stdout, "saved to {p}");
                } else {
                    let _ = writeln!(stdout, "{}", resp.text);
                }
                if let Some(ref sid) = saved_session_id {
                    let _ = writeln!(stderr, "session={sid} model={}", resp.active_model);
                }
            }
            exit_code::OK
        }
    }
}

fn acquire_data_lock<W: Write>(data_dir: &Path, stderr: &mut W) -> Result<FileLock, i32> {
    let lock_path = data_dir.join("gchat.lock");
    FileLock::try_acquire(&lock_path).map_err(|e| match e {
        LockError::Busy(p) => {
            let _ = writeln!(stderr, "LOCK_BUSY: {}", p.display());
            exit_code::LOCK_BUSY
        }
        LockError::Io(io_e) => {
            let _ = writeln!(stderr, "lock error: {io_e}");
            exit_code::GENERAL_ERROR
        }
    })
}

fn map_gemini_error<W: Write>(err: GeminiError, stderr: &mut W) -> i32 {
    let _ = writeln!(stderr, "{err}");
    match err {
        GeminiError::AuthRequired(_) => exit_code::AUTH_REQUIRED,
        GeminiError::RateLimited(_) => exit_code::RATE_LIMITED,
        GeminiError::ModelUnavailable(_)
        | GeminiError::ModelAmbiguous(_)
        | GeminiError::ModelSwitchFailed(_) => exit_code::MODEL_UNAVAILABLE,
        GeminiError::Timeout { .. } | GeminiError::UncertainResult { .. } => exit_code::TIMEOUT,
        GeminiError::ModelDriftDetected { .. } => exit_code::MODEL_DRIFT,
        GeminiError::Protocol(ref message) if message.starts_with("LOCK_BUSY:") => {
            exit_code::LOCK_BUSY
        }
        GeminiError::Cdp(_) | GeminiError::Protocol(_) => exit_code::GENERAL_ERROR,
    }
}

fn resolve_data_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    if let Ok(env_dir) = std::env::var("GCHAT_DATA_DIR") {
        if !env_dir.trim().is_empty() {
            return PathBuf::from(env_dir.trim());
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/gchat")
}

fn is_inside_dir(candidate: &Path, dir: &Path) -> bool {
    let canon_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if let Ok(canon_cand) = fs::canonicalize(candidate) {
        return canon_cand.starts_with(&canon_dir);
    }
    if let Some(parent) = candidate.parent() {
        let parent_ref = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Ok(canon_parent) = fs::canonicalize(parent_ref) {
            let file_name = candidate.file_name().unwrap_or_default();
            return canon_parent.join(file_name).starts_with(&canon_dir);
        }
    }
    candidate.starts_with(dir)
}

fn generate_session_id() -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("s_{ts}_{seq}")
}

#[cfg(test)]
mod test;
