//! An in-memory store behind a tokio RwLock, with the queries the handlers need.

use crate::error::ApiError;
use crate::model::{Id, NewTask, Patch, Priority, Status, Summary, Task};
use chrono::{NaiveDate, NaiveDateTime};
use indexmap::IndexMap;
use tokio::sync::RwLock;
use tracing::{debug, instrument};

#[derive(Default)]
pub struct Store {
    tasks: RwLock<IndexMap<Id, Task>>,
    next: RwLock<u128>,
}

fn allowed(from: Status, to: Status) -> bool {
    use Status::*;
    matches!((from, to), (Todo, InProgress) | (InProgress, Blocked) | (Blocked, InProgress) | (InProgress, Done) | (Todo, Done) | (_, Todo))
}

impl Store {
    #[instrument(skip(self, new), fields(title = %new.title))]
    pub async fn create(&self, new: NewTask, now: NaiveDateTime) -> Result<Id, ApiError> {
        if new.title.trim().is_empty() {
            return Err(ApiError::EmptyTitle);
        }
        let id = {
            let mut n = self.next.write().await;
            *n += 1;
            Id(0x5a5a_0000_0000_4000_8000_0000_0000_0000 | *n)
        };
        let task = Task {
            id,
            title: new.title,
            status: Status::Todo,
            priority: new.priority,
            labels: new.labels,
            created_at: now,
            due: new.due,
            fields: Default::default(),
        };
        debug!(%id, "created");
        self.tasks.write().await.insert(id, task);
        Ok(id)
    }

    pub async fn get(&self, id: Id) -> Result<Task, ApiError> {
        self.tasks.read().await.get(&id).cloned().ok_or(ApiError::NotFound(id))
    }

    #[instrument(skip(self, patch))]
    pub async fn update(&self, id: Id, patch: Patch) -> Result<Task, ApiError> {
        let mut tasks = self.tasks.write().await;
        let t = tasks.get_mut(&id).ok_or(ApiError::NotFound(id))?;
        if let Some(to) = patch.status {
            if !allowed(t.status, to) {
                return Err(ApiError::Transition { from: t.status, to });
            }
            t.status = to;
        }
        if let Some(title) = patch.title {
            t.title = title;
        }
        if let Some(p) = patch.priority {
            t.priority = p;
        }
        for l in patch.add_labels.unwrap_or_default() {
            if !t.labels.contains(&l) {
                t.labels.push(l);
            }
        }
        Ok(t.clone())
    }

    pub async fn delete(&self, id: Id) -> Result<Id, ApiError> {
        self.tasks.write().await.shift_remove(&id).map(|t| t.id).ok_or(ApiError::NotFound(id))
    }

    pub async fn list(&self, status: Option<Status>, min_priority: Priority) -> Vec<Task> {
        let tasks = self.tasks.read().await;
        let mut v: Vec<Task> = tasks.values().filter(|t| status.is_none_or(|s| t.status == s) && t.priority >= min_priority).cloned().collect();
        v.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.created_at.cmp(&b.created_at)));
        v
    }

    pub async fn summary(&self, today: NaiveDate) -> Summary {
        let tasks = self.tasks.read().await;
        let mut by_status = IndexMap::new();
        let mut labels: IndexMap<String, usize> = IndexMap::new();
        let mut overdue = vec![];
        for t in tasks.values() {
            *by_status.entry(t.status).or_insert(0) += 1;
            for l in &t.labels {
                *labels.entry(l.clone()).or_insert(0) += 1;
            }
            if t.status != Status::Done && t.due.is_some_and(|d| d < today) {
                overdue.push(t.id);
            }
        }
        // (sort_by, not IndexMap::sort_keys: its body names `<K as Ord>::cmp`, a path zustc does not resolve yet
        // (mizchi/zust#1345))
        by_status.sort_by(|ka, _, kb, _| ka.cmp(kb));
        labels.sort_by(|ka, a, kb, b| b.cmp(a).then_with(|| ka.cmp(kb)));
        Summary { total: tasks.len(), by_status, overdue, labels }
    }
}
