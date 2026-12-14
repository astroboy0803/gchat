use crate::cdp::CdpClient;
use crate::chrome::{
    build_headless_args, build_login_plan, prepare_profile_dir, resolve_chrome_binary,
    ChromeProcess, TargetOs,
};
use crate::gemini::{AskRequest, AskResponse, GeminiError, GeminiPage, ModelInfo};
use crate::session::{SessionRecord, SessionStore};
use crate::tools::atomic_file::ensure_private_dir;
use crate::tools::file_lock::{FileLock, LockError};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::fs;
use std::io::{self, Read, Write};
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
#[command(name = "gchat", version, about = "Minimal Rust CLI for gemini.google.com via official Chrome CDP pipe")]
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
    fn login(&mut self, data_dir: &Path, chrome_bin: Option<&Path>, novnc_port: u16) -> Result<String, GeminiError>;
    fn list_models(&mut self, data_dir: &Path, chrome_bin: Option<&Path>, use_xvfb: bool) -> Result<Vec<ModelInfo>, GeminiError>;
    fn ask(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError>;
}

pub struct ChromeBackend;

impl Backend for ChromeBackend {
    fn login(&mut self, data_dir: &Path, chrome_bin: Option<&Path>, novnc_port: u16) -> Result<String, GeminiError> {
        let profile = data_dir.join("profile");
        prepare_profile_dir(&profile).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let env_bin = std::env::var("GCHAT_CHROME_BIN").ok();
        let bin = resolve_chrome_binary(chrome_bin, env_bin.as_deref(), TargetOs::current(), |p| p.exists())
            .map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let has_display = std::env::var("DISPLAY").map(|v| !v.is_empty()).unwrap_or(false);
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

    fn list_models(&mut self, data_dir: &Path, chrome_bin: Option<&Path>, use_xvfb: bool) -> Result<Vec<ModelInfo>, GeminiError> {
        let profile = data_dir.join("profile");
        prepare_profile_dir(&profile).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let env_bin = std::env::var("GCHAT_CHROME_BIN").ok();
        let bin = resolve_chrome_binary(chrome_bin, env_bin.as_deref(), TargetOs::current(), |p| p.exists())
            .map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let args = build_headless_args(&profile, use_xvfb);
        let (mut proc_guard, transport) =
            ChromeProcess::spawn_pipe_command(&bin, &args).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let mut page = GeminiPage::new(CdpClient::new(transport));
        let res = page.list_models();
        proc_guard.shutdown(std::time::Duration::from_secs(3));
        res
    }

    fn ask(
        &mut self,
        data_dir: &Path,
        chrome_bin: Option<&Path>,
        use_xvfb: bool,
        req: AskRequest,
    ) -> Result<AskResponse, GeminiError> {
        let profile = data_dir.join("profile");
        prepare_profile_dir(&profile).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let env_bin = std::env::var("GCHAT_CHROME_BIN").ok();
        let bin = resolve_chrome_binary(chrome_bin, env_bin.as_deref(), TargetOs::current(), |p| p.exists())
            .map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let args = build_headless_args(&profile, use_xvfb);
        let (mut proc_guard, transport) =
            ChromeProcess::spawn_pipe_command(&bin, &args).map_err(|e| GeminiError::Protocol(e.to_string()))?;
        let mut page = GeminiPage::new(CdpClient::new(transport));
        let res = page.ask(req);
        proc_guard.shutdown(std::time::Duration::from_secs(3));
        res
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
    let args: Vec<String> = std::env::args().collect();
    let mut backend = ChromeBackend;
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
            let _lock = match acquire_data_lock(&data_dir, stderr) {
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
                            let avail = if m.available { "available" } else { "unavailable" };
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
                let _ = writeln!(stderr, "provide either <prompt> or --prompt-stdin, not both");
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
                let _ = writeln!(stderr, "prompt is required (pass <prompt> or --prompt-stdin)");
                return exit_code::INVALID_INPUT;
            };
            if prompt_text.trim().is_empty() {
                let _ = writeln!(stderr, "prompt must not be empty");
                return exit_code::INVALID_INPUT;
            }

            if ensure_private_dir(&data_dir).is_err() {
                let _ = writeln!(stderr, "failed to initialize data dir: {}", data_dir.display());
                return exit_code::GENERAL_ERROR;
            }

            for f in &files {
                if !f.exists() {
                    let _ = writeln!(stderr, "attachment not found: {}", f.display());
                    return exit_code::INVALID_INPUT;
                }
                if is_inside_dir(f, &data_dir) {
                    let _ = writeln!(stderr, "refusing to attach file inside data-dir: {}", f.display());
                    return exit_code::INVALID_INPUT;
                }
            }
            if let Some(ref out_p) = out {
                if is_inside_dir(out_p, &data_dir) {
                    let _ = writeln!(stderr, "refusing to write --out inside data-dir: {}", out_p.display());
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

            let _lock = match acquire_data_lock(&data_dir, stderr) {
                Ok(l) => l,
                Err(code) => return code,
            };

            let effective_model = model.or_else(|| existing.as_ref().and_then(|r| r.model.clone()));
            let req = AskRequest {
                conversation_url: existing.as_ref().map(|r| r.conversation_url.clone()),
                model: effective_model,
                prompt: prompt_text,
                files,
            };

            let resp = match backend.ask(&data_dir, cli.chrome_bin.as_deref(), cli.xvfb, req) {
                Ok(r) => r,
                Err(e) => return map_gemini_error(e, stderr),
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

            let out_path_str = if let Some(ref out_p) = out {
                if let Err(e) = fs::write(out_p, resp.text.as_bytes()) {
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
                    text: if out_path_str.is_some() { None } else { Some(resp.text) },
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
