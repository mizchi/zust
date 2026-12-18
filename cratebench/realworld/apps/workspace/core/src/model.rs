//! The service's data: serde types with chrono dates, uuids and IndexMap fields.

use chrono::{NaiveDate, NaiveDateTime};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// A task's id: 128 bits written as a uuid's text (8-4-4-4-12 hex digits). Its serde impls are written here, as
/// applications often do for their id types. (Not the uuid crate: in this graph of crates its code does not build with
/// zustc yet (mizchi/zust#1344))
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id(pub u128);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadId;

impl fmt::Display for BadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a uuid")
    }
}

impl std::error::Error for BadId {}

impl Id {
    pub fn parse(s: &str) -> Result<Id, BadId> {
        let groups: Vec<&str> = s.split('-').collect();
        if groups.iter().map(|g| g.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
            return Err(BadId);
        }
        // (digit by digit, not u128::from_str_radix: with num-traits in the graph of crates (chrono's), zustc calls
        // num-traits' `Num::from_str_radix`, which calls itself (mizchi/zust#1340))
        groups.concat().chars().try_fold(0u128, |n, c| c.to_digit(16).map(|d| n << 4 | d as u128)).map(Id).ok_or(BadId)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = format!("{:032x}", self.0);
        write!(f, "{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Id::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, ws_derive::Describe)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: Id,
    pub title: String,
    pub status: Status,
    pub priority: Priority,
    #[serde(default)]
    pub labels: Vec<String>,
    // (written by a function of its own: chrono's Serialize for NaiveDateTime calls `self.inner.fmt(f)` under a `Debug`
    // bound, which zustc dispatched to Display until mizchi/zust#1339 was fixed, losing the text's `T`. Kept so that the
    // benchmark's code stays the same)
    #[serde(serialize_with = "iso8601")]
    pub created_at: NaiveDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<NaiveDate>,
    // (a BTreeMap: tasks are cloned, and IndexMap's clone reaches hashbrown code that zustc rejects yet
    // (mizchi/zust#1346))
    #[serde(default)]
    pub fields: BTreeMap<String, serde_json::Value>,
}

fn iso8601<S: Serializer>(t: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&t.format("%Y-%m-%dT%H:%M:%S"))
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, ws_derive::Describe)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Todo,
    InProgress,
    Blocked,
    Done,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ws_derive::Describe)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    Normal,
    High,
    Urgent,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTask {
    pub title: String,
    #[serde(default = "default_priority")]
    pub priority: Priority,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub due: Option<NaiveDate>,
}

fn default_priority() -> Priority {
    Priority::Normal
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    pub title: Option<String>,
    pub status: Option<Status>,
    pub priority: Option<Priority>,
    pub add_labels: Option<Vec<String>>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub total: usize,
    pub by_status: IndexMap<Status, usize>,
    pub overdue: Vec<Id>,
    pub labels: IndexMap<String, usize>,
}

#[derive(Serialize, Debug)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Created { id: Id },
    Task { task: Task },
    List { tasks: Vec<Task> },
    Summary(Summary),
    Deleted { id: Id },
    Error { status: u16, message: String },
}
