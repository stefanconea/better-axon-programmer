use thiserror::Error;

/// Errors from the link and the protocol layers.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Error {
    /// No reply within the time allowed.
    #[error("timeout: {0}")]
    Timeout(String),
    /// The USB device is not there (not plugged in, not permitted) or an I/O call failed.
    #[error("{0}")]
    Io(String),
    /// A reply that is not what the protocol promises.
    #[error("{0}")]
    Protocol(String),
    /// A firmware file that cannot be used.
    #[error("{0}")]
    Firmware(String),
}

pub type Result<T> = std::result::Result<T, Error>;
