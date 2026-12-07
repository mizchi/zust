//! The service's errors: thiserror for the typed ones, anyhow at the edges.

use thiserror::Error;
use crate::model::Id;

// (`#[from]` and `#[source]` are on fields of struct-like variants: on a tuple variant thiserror writes
// `ApiError::Body { 0: source }`, which zustc does not read yet (mizchi/zust#1341))
#[derive(Error, Debug)]
pub enum ApiError {
    #[error("no route for {method} {path}")]
    NoRoute { method: String, path: String },
    #[error("task {0} not found")]
    NotFound(Id),
    #[error("bad request body: {source}")]
    Body {
        #[from]
        source: serde_json::Error,
    },
    #[error("bad id {text:?}")]
    BadId {
        text: String,
        #[source]
        source: crate::model::BadId,
    },
    #[error("bad date {text:?}")]
    BadDate {
        text: String,
        #[source]
        source: chrono::ParseError,
    },
    #[error("title must not be empty")]
    EmptyTitle,
    #[error("cannot move a task from {from:?} to {to:?}")]
    Transition { from: crate::model::Status, to: crate::model::Status },
}

impl ApiError {
    pub fn status(&self) -> u16 {
        match self {
            ApiError::NoRoute { .. } | ApiError::NotFound(_) => 404,
            ApiError::Transition { .. } => 409,
            _ => 400,
        }
    }
}
