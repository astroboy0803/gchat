use crate::tools::atomic_file::ensure_private_dir;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum LockError {
    Busy(PathBuf),
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::Busy(p) => write!(f, "lock busy: {}", p.display()),
            LockError::Io(e) => write!(f, "lock io error: {e}"),
        }
    }
}

impl std::error::Error for LockError {}

pub struct FileLock {
    file: File,
}

impl FileLock {
    pub fn try_acquire(path: &Path) -> Result<Self, LockError> {
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => {
                return Err(LockError::Io(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("lock path must have a parent directory: {}", path.display()),
                )));
            }
        };
        ensure_private_dir(parent).map_err(LockError::Io)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(LockError::Io)?;

        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Err(LockError::Busy(path.to_path_buf()));
            }
            return Err(LockError::Io(err));
        }

        Ok(Self { file })
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

#[cfg(test)]
mod test;
