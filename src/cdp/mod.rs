use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_EVENT_QUEUE: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

#[derive(Debug)]
pub enum CdpError {
    Closed,
    Timeout,
    Protocol(String),
    Remote { code: i64, message: String },
    Io(io::Error),
}

impl fmt::Display for CdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CdpError::Closed => write!(f, "cdp transport closed"),
            CdpError::Timeout => write!(f, "cdp call timed out"),
            CdpError::Protocol(m) => write!(f, "cdp protocol error: {m}"),
            CdpError::Remote { code, message } => write!(f, "cdp remote error {code}: {message}"),
            CdpError::Io(e) => write!(f, "cdp io error: {e}"),
        }
    }
}

impl std::error::Error for CdpError {}

pub trait CdpTransport {
    fn dropped_events(&self) -> u64 {
        0
    }
    fn send_frame(&mut self, json: &str) -> Result<(), CdpError>;
    fn send_frame_until(&mut self, json: &str, _deadline: Instant) -> Result<(), CdpError> {
        self.send_frame(json)
    }
    fn recv_frame(&mut self, deadline: Instant) -> Result<String, CdpError>;
}

pub struct PipeTransport<W: Write, R: BufRead> {
    writer: W,
    reader: R,
    max_frame_bytes: usize,
}

impl<W: Write, R: BufRead> PipeTransport<W, R> {
    pub fn new(writer: W, reader: R) -> Self {
        Self {
            writer,
            reader,
            max_frame_bytes: MAX_FRAME_BYTES,
        }
    }

    pub fn with_max_frame_bytes(mut self, max_bytes: usize) -> Self {
        self.max_frame_bytes = max_bytes;
        self
    }

    pub fn into_inner(self) -> (W, R) {
        (self.writer, self.reader)
    }
}

impl<W: Write, R: BufRead> CdpTransport for PipeTransport<W, R> {
    fn send_frame(&mut self, json: &str) -> Result<(), CdpError> {
        if json.as_bytes().contains(&0) {
            return Err(CdpError::Protocol(
                "outgoing frame must not contain embedded NUL byte".into(),
            ));
        }
        if json.len() > self.max_frame_bytes {
            return Err(CdpError::Protocol("outgoing frame exceeds limit".into()));
        }
        self.writer
            .write_all(json.as_bytes())
            .map_err(CdpError::Io)?;
        self.writer.write_all(&[0]).map_err(CdpError::Io)?;
        self.writer.flush().map_err(CdpError::Io)?;
        Ok(())
    }

    fn recv_frame(&mut self, deadline: Instant) -> Result<String, CdpError> {
        if Instant::now() > deadline {
            return Err(CdpError::Timeout);
        }
        let mut buf = Vec::new();
        let n = self
            .reader
            .by_ref()
            .take((self.max_frame_bytes + 2) as u64)
            .read_until(0, &mut buf)
            .map_err(CdpError::Io)?;
        if n == 0 {
            return Err(CdpError::Closed);
        }
        if buf.len() > self.max_frame_bytes + 1 {
            return Err(CdpError::Protocol("incoming frame exceeds limit".into()));
        }
        if buf.last() != Some(&0) {
            return Err(CdpError::Protocol(
                "truncated frame before NUL delimiter".into(),
            ));
        }
        buf.pop();
        String::from_utf8(buf).map_err(|e| CdpError::Protocol(format!("invalid utf-8 frame: {e}")))
    }
}

/// 真實 Chrome FD 使用非阻塞 I/O；poll 及重試共用同一 deadline。
pub struct FdPipeTransport {
    writer: File,
    reader: File,
    max_frame_bytes: usize,
}

impl FdPipeTransport {
    pub fn new(writer: OwnedFd, reader: OwnedFd) -> io::Result<Self> {
        for fd in [&writer, &reader] {
            let raw = fd.as_raw_fd();
            // 保留既有 flags，僅加入非阻塞。
            if unsafe {
                libc::fcntl(
                    raw,
                    libc::F_SETFL,
                    libc::fcntl(raw, libc::F_GETFL) | libc::O_NONBLOCK,
                )
            } < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self {
            writer: writer.into(),
            reader: reader.into(),
            max_frame_bytes: MAX_FRAME_BYTES,
        })
    }

    pub fn with_max_frame_bytes(mut self, max: usize) -> Self {
        self.max_frame_bytes = max;
        self
    }

    fn wait(fd: i32, events: i16, deadline: Instant) -> Result<(), CdpError> {
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or(CdpError::Timeout)?;
            let ms = remaining
                .as_millis()
                .saturating_add(1)
                .min(i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd,
                events,
                revents: 0,
            };
            let n = unsafe { libc::poll(&mut pfd, 1, ms) };
            if n > 0 {
                return Ok(());
            }
            if n == 0 {
                return Err(CdpError::Timeout);
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(CdpError::Io(err));
            }
        }
    }
}

impl CdpTransport for FdPipeTransport {
    fn send_frame(&mut self, json: &str) -> Result<(), CdpError> {
        self.send_frame_until(json, Instant::now() + Duration::from_secs(30))
    }

    fn send_frame_until(&mut self, json: &str, deadline: Instant) -> Result<(), CdpError> {
        if json.len() > self.max_frame_bytes || json.as_bytes().contains(&0) {
            return Err(CdpError::Protocol("invalid outgoing frame".into()));
        }
        let frame = [json.as_bytes(), &[0]].concat();
        let mut offset = 0;
        while offset < frame.len() {
            Self::wait(self.writer.as_raw_fd(), libc::POLLOUT, deadline)?;
            match self.writer.write(&frame[offset..]) {
                Ok(0) => return Err(CdpError::Closed),
                Ok(n) => offset += n,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) => {}
                Err(e) => return Err(pipe_io_error(e, false)),
            }
        }
        Ok(())
    }

    fn recv_frame(&mut self, deadline: Instant) -> Result<String, CdpError> {
        let mut frame = Vec::new();
        loop {
            Self::wait(self.reader.as_raw_fd(), libc::POLLIN, deadline)?;
            let mut byte = [0];
            match self.reader.read(&mut byte) {
                Ok(0) if frame.is_empty() => return Err(CdpError::Closed),
                Ok(0) => {
                    return Err(CdpError::Protocol(
                        "truncated frame before NUL delimiter".into(),
                    ))
                }
                Ok(_) if byte[0] == 0 => {
                    return String::from_utf8(frame).map_err(|e| CdpError::Protocol(e.to_string()))
                }
                Ok(_) => {
                    frame.push(byte[0]);
                    if frame.len() > self.max_frame_bytes {
                        return Err(CdpError::Protocol("incoming frame exceeds limit".into()));
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) => {}
                Err(e) => return Err(pipe_io_error(e, !frame.is_empty())),
            }
        }
    }
}

fn pipe_io_error(error: io::Error, partial_frame: bool) -> CdpError {
    match error.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe if partial_frame => {
            CdpError::Protocol("truncated frame before NUL delimiter".into())
        }
        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe => CdpError::Closed,
        _ => CdpError::Io(error),
    }
}

struct PipeHub<T> {
    transport: T,
    next_id: u64,
    responses: HashMap<u64, Value>,
    events: HashMap<Option<String>, VecDeque<Value>>,
    dropped: u64,
}

/// 每個分頁持有獨立 handle；只在單次 pipe I/O 期間持鎖。
pub struct SharedPipeTransport<T> {
    hub: Arc<Mutex<PipeHub<T>>>,
    session: Option<String>,
    pending: Option<(u64, Value)>,
}

impl<T: CdpTransport> SharedPipeTransport<T> {
    pub fn new(transport: T) -> Self {
        Self {
            hub: Arc::new(Mutex::new(PipeHub {
                transport,
                next_id: 1,
                responses: HashMap::new(),
                events: HashMap::new(),
                dropped: 0,
            })),
            session: None,
            pending: None,
        }
    }
    pub fn fork(&self) -> Self {
        Self {
            hub: self.hub.clone(),
            session: None,
            pending: None,
        }
    }
    fn lock_until(
        hub_ref: &Arc<Mutex<PipeHub<T>>>,
        deadline: Instant,
    ) -> Result<std::sync::MutexGuard<'_, PipeHub<T>>, CdpError> {
        loop {
            if Instant::now() >= deadline {
                return Err(CdpError::Timeout);
            }
            match hub_ref.try_lock() {
                Ok(hub) => return Ok(hub),
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(_) => return Err(CdpError::Protocol("pipe lock poisoned".into())),
            }
        }
    }
}

impl<T> Drop for SharedPipeTransport<T> {
    fn drop(&mut self) {
        if self.session.is_some() {
            self.hub.lock().unwrap().events.remove(&self.session);
        }
    }
}

impl<T: CdpTransport> CdpTransport for SharedPipeTransport<T> {
    fn dropped_events(&self) -> u64 {
        self.hub.lock().unwrap().dropped
    }
    fn send_frame(&mut self, frame: &str) -> Result<(), CdpError> {
        self.send_frame_until(frame, Instant::now() + Duration::from_secs(30))
    }
    fn send_frame_until(&mut self, frame: &str, deadline: Instant) -> Result<(), CdpError> {
        let mut request: Value =
            serde_json::from_str(frame).map_err(|e| CdpError::Protocol(e.to_string()))?;
        let mut hub = Self::lock_until(&self.hub, deadline)?;
        let wire_id = hub.next_id;
        hub.next_id += 1;
        self.pending = Some((wire_id, request["id"].clone()));
        self.session = request["sessionId"].as_str().map(str::to_owned);
        request["id"] = json!(wire_id);
        hub.transport
            .send_frame_until(&request.to_string(), deadline)
    }
    fn recv_frame(&mut self, deadline: Instant) -> Result<String, CdpError> {
        let (wire_id, local_id) = self
            .pending
            .clone()
            .ok_or_else(|| CdpError::Protocol("no pending command".into()))?;
        let mut hub = Self::lock_until(&self.hub, deadline)?;
        loop {
            if let Some(event) = hub
                .events
                .get_mut(&self.session)
                .and_then(VecDeque::pop_front)
            {
                return Ok(event.to_string());
            }
            if let Some(mut response) = hub.responses.remove(&wire_id) {
                response["id"] = local_id;
                self.pending = None;
                return Ok(response.to_string());
            }
            let raw = hub.transport.recv_frame(deadline)?;
            let message: Value =
                serde_json::from_str(&raw).map_err(|e| CdpError::Protocol(e.to_string()))?;
            if let Some(id) = message["id"].as_u64() {
                hub.responses.insert(id, message);
            } else if message["method"].is_string() {
                let session = message["sessionId"].as_str().map(str::to_owned);
                let queue = hub.events.entry(session).or_default();
                let lost = queue.len() >= MAX_EVENT_QUEUE;
                if lost {
                    queue.pop_front();
                }
                queue.push_back(message);
                if lost {
                    hub.dropped += 1;
                }
            }
        }
    }
}

pub struct CdpClient<T: CdpTransport> {
    transport: T,
    next_id: u64,
    events: VecDeque<CdpEvent>,
    dropped_events: u64,
    max_events: usize,
}

impl<T: CdpTransport> CdpClient<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            next_id: 1,
            events: VecDeque::new(),
            dropped_events: 0,
            max_events: MAX_EVENT_QUEUE,
        }
    }

    pub fn with_max_events(mut self, max_events: usize) -> Self {
        self.max_events = max_events.max(1);
        self
    }

    pub fn dropped_events(&self) -> u64 {
        self.dropped_events + self.transport.dropped_events()
    }

    pub fn call(
        &mut self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut req = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        if let Some(sid) = session_id {
            req["sessionId"] = Value::String(sid.to_string());
        }
        let frame = serde_json::to_string(&req)
            .map_err(|e| CdpError::Protocol(format!("failed to serialize request: {e}")))?;
        let deadline = Instant::now() + timeout;
        self.transport.send_frame_until(&frame, deadline)?;
        loop {
            if Instant::now() > deadline {
                return Err(CdpError::Timeout);
            }
            let raw = self.transport.recv_frame(deadline)?;
            let msg: Value = serde_json::from_str(&raw)
                .map_err(|e| CdpError::Protocol(format!("invalid json frame: {e}")))?;
            if let Some(resp_id) = msg.get("id").and_then(|v| v.as_u64()) {
                if resp_id == id {
                    if let Some(err) = msg.get("error") {
                        let code = err.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
                        let message = err
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown cdp error")
                            .to_string();
                        return Err(CdpError::Remote { code, message });
                    }
                    return Ok(msg.get("result").cloned().unwrap_or_else(|| json!({})));
                }
            } else if let Some(ev_method) = msg.get("method").and_then(|v| v.as_str()) {
                if self.events.len() >= self.max_events {
                    self.events.pop_front();
                    self.dropped_events += 1;
                }
                self.events.push_back(CdpEvent {
                    method: ev_method.to_string(),
                    params: msg.get("params").cloned().unwrap_or_else(|| json!({})),
                    session_id: msg
                        .get("sessionId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                });
            }
        }
    }

    pub fn drain_events(&mut self) -> Vec<CdpEvent> {
        self.events.drain(..).collect()
    }
}

#[cfg(test)]
mod test;
