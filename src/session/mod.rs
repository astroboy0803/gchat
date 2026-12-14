use crate::tools::atomic_file::write_private_file;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const CURRENT_VERSION: u32 = 1;
const GEMINI_URL_PREFIX: &str = "https://gemini.google.com/";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub conversation_url: String,
    pub model: Option<String>,
    pub updated_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    sessions: BTreeMap<String, SessionRecord>,
}

impl Default for SessionFile {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            sessions: BTreeMap::new(),
        }
    }
}

#[derive(Debug)]
pub enum SessionError {
    Corrupt(String),
    InvalidInput(String),
    Io(io::Error),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::Corrupt(m) => write!(f, "corrupt sessions store: {m}"),
            SessionError::InvalidInput(m) => write!(f, "invalid session input: {m}"),
            SessionError::Io(e) => write!(f, "session io error: {e}"),
        }
    }
}

impl std::error::Error for SessionError {}

pub struct SessionStore {
    path: PathBuf,
}

impl SessionStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_file(&self) -> Result<SessionFile, SessionError> {
        if !self.path.exists() {
            return Ok(SessionFile::default());
        }
        let raw = fs::read_to_string(&self.path).map_err(SessionError::Io)?;
        let parsed: SessionFile = serde_json::from_str(&raw)
            .map_err(|e| SessionError::Corrupt(format!("{}: {e}", self.path.display())))?;
        if parsed.version != CURRENT_VERSION {
            return Err(SessionError::Corrupt(format!(
                "unsupported sessions version: {}",
                parsed.version
            )));
        }
        Ok(parsed)
    }

    fn write_file(&self, data: &SessionFile) -> Result<(), SessionError> {
        let bytes = serde_json::to_vec_pretty(data)
            .map_err(|e| SessionError::Corrupt(e.to_string()))?;
        write_private_file(&self.path, &bytes).map_err(SessionError::Io)
    }

    pub fn load(&self) -> Result<BTreeMap<String, SessionRecord>, SessionError> {
        Ok(self.read_file()?.sessions)
    }

    pub fn get(&self, session_id: &str) -> Result<Option<SessionRecord>, SessionError> {
        Ok(self.read_file()?.sessions.remove(session_id))
    }

    pub fn upsert(&self, session_id: &str, record: SessionRecord) -> Result<(), SessionError> {
        validate_session_id(session_id)?;
        validate_conversation_url(&record.conversation_url)?;
        if let Some(ref m) = record.model {
            if m.trim().is_empty() {
                return Err(SessionError::InvalidInput("model must not be blank".into()));
            }
        }
        let mut file = self.read_file()?;
        file.sessions.insert(session_id.to_string(), record);
        self.write_file(&file)
    }

    pub fn list(&self) -> Result<Vec<(String, SessionRecord)>, SessionError> {
        let mut items: Vec<_> = self.read_file()?.sessions.into_iter().collect();
        items.sort_by(|a, b| {
            b.1.updated_at_unix
                .cmp(&a.1.updated_at_unix)
                .then_with(|| a.0.cmp(&b.0))
        });
        Ok(items)
    }

    pub fn remove(&self, session_id: &str) -> Result<bool, SessionError> {
        let mut file = self.read_file()?;
        if file.sessions.remove(session_id).is_some() {
            self.write_file(&file)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

pub fn validate_session_id(id: &str) -> Result<(), SessionError> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(SessionError::InvalidInput(format!(
            "invalid session_id: {id}"
        )));
    }
    Ok(())
}

pub fn validate_conversation_url(url: &str) -> Result<(), SessionError> {
    if !url.starts_with(GEMINI_URL_PREFIX) || url.len() <= GEMINI_URL_PREFIX.len() {
        return Err(SessionError::InvalidInput(format!(
            "invalid gemini conversation_url: {url}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod test;
