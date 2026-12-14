use crate::tools::atomic_file::ensure_private_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub struct PacingGate {
    min_interval: Duration,
    next_allowed: Mutex<Option<Instant>>,
}

impl PacingGate {
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            next_allowed: Mutex::new(None),
        }
    }

    pub fn reserve_wait(&self, now: Instant) -> Duration {
        let mut guard = self.next_allowed.lock().unwrap();
        match *guard {
            None => {
                *guard = Some(now + self.min_interval);
                Duration::ZERO
            }
            Some(next) if now >= next => {
                *guard = Some(now + self.min_interval);
                Duration::ZERO
            }
            Some(next) => {
                let wait = next.saturating_duration_since(now);
                *guard = Some(next + self.min_interval);
                wait
            }
        }
    }

    pub fn acquire(&self) {
        let wait = self.reserve_wait(Instant::now());
        if !wait.is_zero() {
            thread::sleep(wait);
        }
    }
}

pub struct SessionCoordinator {
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

pub struct SessionGuard {
    _guard: Option<std::sync::MutexGuard<'static, ()>>,
    _arc: Option<Arc<Mutex<()>>>,
}

impl Default for SessionCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionCoordinator {
    pub fn new() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_session_mutex(&self, session_id: &str) -> Arc<Mutex<()>> {
        let mut map = self.locks.lock().unwrap();
        map.entry(session_id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn acquire_session(&self, session_id: Option<&str>) -> Option<Arc<Mutex<()>>> {
        session_id.map(|id| self.get_session_mutex(id))
    }
}

pub struct IdleTracker {
    idle_limit: Duration,
    active: usize,
    last_activity: Instant,
}

impl IdleTracker {
    pub fn new(idle_limit: Duration, now: Instant) -> Self {
        Self {
            idle_limit,
            active: 0,
            last_activity: now,
        }
    }

    pub fn begin_job(&mut self, now: Instant) {
        self.active += 1;
        self.last_activity = now;
    }

    pub fn end_job(&mut self, now: Instant) {
        self.active = self.active.saturating_sub(1);
        self.last_activity = now;
    }

    pub fn active_jobs(&self) -> usize {
        self.active
    }

    pub fn should_shutdown(&self, now: Instant) -> bool {
        self.active == 0 && now.saturating_duration_since(self.last_activity) >= self.idle_limit
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DaemonRequest {
    Ping,
    Shutdown,
    Models {
        chrome_bin: Option<PathBuf>,
        use_xvfb: bool,
    },
    Ask {
        chrome_bin: Option<PathBuf>,
        use_xvfb: bool,
        request: crate::gemini::AskRequest,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    pub message: String,
}

pub struct DaemonServer {
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl DaemonServer {
    pub fn start(socket_path: impl Into<PathBuf>) -> io::Result<Self> {
        Self::start_with_handler(
            socket_path,
            Duration::ZERO,
            Duration::from_secs(120),
            |_| DaemonResponse {
                ok: false,
                message: "no business handler".into(),
            },
        )
    }

    pub fn start_with_handler(
        socket_path: impl Into<PathBuf>,
        min_interval: Duration,
        idle: Duration,
        handler: impl Fn(DaemonRequest) -> DaemonResponse + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let socket_path = socket_path.into();
        if let Some(parent) = socket_path.parent() {
            ensure_private_dir(parent)?;
        }
        if socket_path.exists() {
            fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let sock_bg = socket_path.clone();
        let handler = Arc::new(handler);
        let tracker = Arc::new(Mutex::new(IdleTracker::new(idle, Instant::now())));
        let gate = Arc::new(PacingGate::new(min_interval));
        let coord = Arc::new(SessionCoordinator::new());
        let handle = thread::spawn(move || {
            let mut workers = Vec::new();
            while !stop_bg.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        tracker.lock().unwrap().begin_job(Instant::now());
                        let (tracker, stop, handler, gate, coord) = (
                            tracker.clone(),
                            stop_bg.clone(),
                            handler.clone(),
                            gate.clone(),
                            coord.clone(),
                        );
                        workers.push(thread::spawn(move || {
                            let _ = handle_connection(stream, &stop, &gate, &coord, &*handler);
                            tracker.lock().unwrap().end_job(Instant::now());
                        }));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        if tracker.lock().unwrap().should_shutdown(Instant::now()) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
                workers.retain(|w| !w.is_finished());
            }
            for worker in workers {
                let _ = worker.join();
            }
            let _ = fs::remove_file(&sock_bg);
        });
        Ok(Self {
            socket_path,
            stop,
            handle: Some(handle),
        })
    }

    /// 等待閒置或 shutdown 自動停止。
    pub fn wait(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn join(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for DaemonServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn handle_connection(
    mut stream: UnixStream,
    stop: &AtomicBool,
    gate: &PacingGate,
    coord: &SessionCoordinator,
    handler: &dyn Fn(DaemonRequest) -> DaemonResponse,
) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut line = String::new();
    {
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut line)?;
    }
    let resp = match serde_json::from_str::<DaemonRequest>(line.trim()) {
        Ok(DaemonRequest::Ping) => DaemonResponse {
            ok: true,
            message: "pong".into(),
        },
        Ok(DaemonRequest::Shutdown) => {
            stop.store(true, Ordering::SeqCst);
            DaemonResponse {
                ok: true,
                message: "shutting_down".into(),
            }
        }
        Ok(req) => {
            let key = match &req {
                DaemonRequest::Ask { request, .. } => request.conversation_url.as_deref(),
                _ => None,
            };
            let lock = coord.acquire_session(key);
            let _guard = lock.as_ref().map(|m| m.lock().unwrap());
            gate.acquire();
            handler(req)
        }
        Err(e) => DaemonResponse {
            ok: false,
            message: format!("invalid request: {e}"),
        },
    };
    let out = serde_json::to_string(&resp).unwrap() + "\n";
    stream.write_all(out.as_bytes())?;
    stream.flush()?;
    Ok(())
}

pub struct DaemonClient {
    socket_path: PathBuf,
}

impl DaemonClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    pub fn send(&self, req: &DaemonRequest) -> io::Result<DaemonResponse> {
        let mut stream = UnixStream::connect(&self.socket_path)?;
        let line = serde_json::to_string(req)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
            + "\n";
        stream.write_all(line.as_bytes())?;
        stream.flush()?;
        let mut resp = String::new();
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut resp)?;
        serde_json::from_str(resp.trim()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn ping(&self) -> io::Result<DaemonResponse> {
        self.send(&DaemonRequest::Ping)
    }

    pub fn shutdown(&self) -> io::Result<DaemonResponse> {
        self.send(&DaemonRequest::Shutdown)
    }
}

#[cfg(test)]
mod test;
