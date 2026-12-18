//! Requests as text lines (`METHOD /path?query body`), routed with regexes to async handlers.

use crate::error::ApiError;
use crate::model::{NewTask, Patch, Priority, Response, Status};
use crate::store::Store;
use chrono::{NaiveDate, NaiveDateTime};
use regex::Regex;
use std::sync::OnceLock;
use tracing::{info_span, Instrument};
use crate::model::Id;

// (OnceLock, not LazyLock: zustc's std has no `LazyLock` yet (mizchi/zust#250))
struct Patterns {
    request: Regex,
    task_path: Regex,
    query_pair: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        request: Regex::new(r"^(?P<method>[A-Z]+) (?P<path>/[^ ?]*)(?:\?(?P<query>[^ ]*))?(?: (?P<body>.*))?$").unwrap(),
        task_path: Regex::new(r"^/tasks/(?P<id>[0-9a-fA-F-]{36})$").unwrap(),
        query_pair: Regex::new(r"(?P<k>[a-z_]+)=(?P<v>[^&]*)").unwrap(),
    })
}

pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: Vec<(&'a str, &'a str)>,
    pub body: &'a str,
}

pub fn parse(line: &str) -> Option<Request<'_>> {
    let c = patterns().request.captures(line)?;
    let query = c.name("query").map(|q| patterns().query_pair.captures_iter(q.as_str()).map(|p| (p.name("k").unwrap().as_str(), p.name("v").unwrap().as_str())).collect()).unwrap_or_default();
    Some(Request { method: c.name("method")?.as_str(), path: c.name("path")?.as_str(), query, body: c.name("body").map_or("", |b| b.as_str()) })
}

fn task_id(path: &str) -> Option<Result<Id, ApiError>> {
    let c = patterns().task_path.captures(path)?;
    // (borrowed first: `c["id"].to_string()` is a false "cannot move out of an indexed place" in zustc (mizchi/zust#1350))
    let s = &c["id"];
    Some(Id::parse(s).map_err(|e| ApiError::BadId { text: s.to_string(), source: e }))
}

fn status_of(s: &str) -> Option<Status> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

pub async fn route(store: &Store, req: &Request<'_>, now: NaiveDateTime) -> Result<Response, ApiError> {
    let span = info_span!("route", method = req.method, path = req.path);
    // (an async fn under the span, not an `async move { .. }` block: zustc does not infer the type of a block whose
    // value comes from `?` and the function's return yet (mizchi/zust#1348))
    dispatch(store, req, now).instrument(span).await
}

async fn dispatch(store: &Store, req: &Request<'_>, now: NaiveDateTime) -> Result<Response, ApiError> {
    {
        match (req.method, req.path) {
            ("POST", "/tasks") => {
                let new: NewTask = serde_json::from_str(req.body)?;
                Ok(Response::Created { id: store.create(new, now).await? })
            }
            ("GET", "/tasks") => {
                let status = req.query.iter().find(|(k, _)| *k == "status").and_then(|(_, v)| status_of(v));
                let min = req.query.iter().find(|(k, _)| *k == "min").and_then(|(_, v)| serde_json::from_value(serde_json::Value::String(v.to_string())).ok()).unwrap_or(Priority::Low);
                Ok(Response::List { tasks: store.list(status, min).await })
            }
            ("GET", "/summary") => {
                let today = match req.query.iter().find(|(k, _)| *k == "today") {
                    Some((_, v)) => NaiveDate::parse_from_str(v, "%Y-%m-%d").map_err(|e| ApiError::BadDate { text: v.to_string(), source: e })?,
                    None => now.date(),
                };
                Ok(Response::Summary(store.summary(today).await))
            }
            (m, p) => match (m, task_id(p)) {
                ("GET", Some(id)) => Ok(Response::Task { task: store.get(id?).await? }),
                ("PATCH", Some(id)) => {
                    let patch: Patch = serde_json::from_str(req.body)?;
                    Ok(Response::Task { task: store.update(id?, patch).await? })
                }
                ("DELETE", Some(id)) => Ok(Response::Deleted { id: store.delete(id?).await? }),
                _ => Err(ApiError::NoRoute { method: m.to_string(), path: p.to_string() }),
            },
        }
    }
}
