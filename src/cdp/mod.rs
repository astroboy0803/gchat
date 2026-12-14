use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, BufRead, Write};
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
    fn send_frame(&mut self, json: &str) -> Result<(), CdpError>;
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
        self.writer.write_all(json.as_bytes()).map_err(CdpError::Io)?;
        self.writer.write_all(&[0]).map_err(CdpError::Io)?;
        self.writer.flush().map_err(CdpError::Io)?;
        Ok(())
    }

    fn recv_frame(&mut self, deadline: Instant) -> Result<String, CdpError> {
        if Instant::now() > deadline {
            return Err(CdpError::Timeout);
        }
        let mut buf = Vec::new();
        let n = self.reader.read_until(0, &mut buf).map_err(CdpError::Io)?;
        if n == 0 {
            return Err(CdpError::Closed);
        }
        if buf.len() > self.max_frame_bytes + 1 {
            return Err(CdpError::Protocol("incoming frame exceeds limit".into()));
        }
        if buf.last() != Some(&0) {
            return Err(CdpError::Protocol("truncated frame before NUL delimiter".into()));
        }
        buf.pop();
        String::from_utf8(buf).map_err(|e| CdpError::Protocol(format!("invalid utf-8 frame: {e}")))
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
        self.dropped_events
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
        self.transport.send_frame(&frame)?;

        let deadline = Instant::now() + timeout;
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
