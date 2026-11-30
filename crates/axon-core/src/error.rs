//! The error type shared by the link, protocol, settings and firmware layers.

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Error {
    #[error("timeout: {0}")]
    Timeout(String),

    #[error("{0}")]
    Io(String),

    #[error("{0}")]
    Protocol(String),

    #[error("{0}")]
    Firmware(String),
}

pub type Result<T> = std::result::Result<T, Error>;
