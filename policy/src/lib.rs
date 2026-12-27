#![cfg_attr(any(doc, doctest), doc = include_str!("../README.md"))]
#![forbid(unsafe_code)]

mod model;
mod policy;
mod scheduler;
mod store;

pub use model::*;
pub use policy::{Policy, Rules};
pub use scheduler::Batch;
pub use store::{Session, SessionPage, Store};

use std::{fmt, io};

/// Failures never authorize a release. Keep the source page or saved entry.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Json(serde_json::Error),
    Private,
    WrongProfile,
    InvalidRecord,
    UnsupportedVersion,
    UnsafeNavigation,
    Protected,
    Stale,
    Conflict,
    Missing,
    GenerationExhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Io(e) => return write!(f, "recovery storage error ({e})"),
            Self::Json(e) => return write!(f, "invalid recovery data ({e})"),
            Self::Private => "private pages cannot use persistent recovery",
            Self::WrongProfile => "page belongs to another profile",
            Self::InvalidRecord => "invalid page or recovery record",
            Self::UnsupportedVersion => "unsupported recovery format",
            Self::UnsafeNavigation => "navigation is not a confirmed, repeatable HTTP(S) GET",
            Self::Protected => "automatic release is disabled or the page is protected",
            Self::Stale => "superseded page generation or snapshot",
            Self::Conflict => "a different entry already owns this key",
            Self::Missing => "no saved entry for this page",
            Self::GenerationExhausted => "no newer generation is available",
        })
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}
