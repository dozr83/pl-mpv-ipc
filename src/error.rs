use std::fmt;

/// Errors returned by the mpv IPC layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MpvIpcError {
    /// Could not connect to the IPC endpoint.
    Connect(String),
    /// Socket or pipe I/O failed.
    Io(String),
    /// JSON encoding or decoding failed.
    Json(String),
    /// A command response timed out.
    Timeout,
    /// The IPC connection closed.
    Disconnected,
    /// An internal mutex was poisoned.
    LockPoisoned,
    /// mpv returned an error string.
    Mpv(String),
}

impl fmt::Display for MpvIpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(msg) => write!(f, "connect failed: {msg}"),
            Self::Io(msg) => write!(f, "I/O failed: {msg}"),
            Self::Json(msg) => write!(f, "JSON failed: {msg}"),
            Self::Timeout => write!(f, "mpv IPC response timed out"),
            Self::Disconnected => write!(f, "mpv IPC disconnected"),
            Self::LockPoisoned => write!(f, "mpv IPC lock poisoned"),
            Self::Mpv(msg) => write!(f, "mpv error: {msg}"),
        }
    }
}

impl std::error::Error for MpvIpcError {}

pub type MpvIpcResult<T> = Result<T, MpvIpcError>;
