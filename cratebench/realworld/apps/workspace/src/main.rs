//! The service app (cratebench/realworld/apps/service) as a workspace: its model, store and errors in the ws-core
//! library, with a derive of the workspace's own (ws-derive), and the app at the root.
//!
//! A small task-tracker service the way one is put together from popular crates: serde and serde_json for the API,
//! tokio's RwLock (on a `block_on` of its own), tracing's `#[instrument]`, regex routing, chrono dates, uuid-style ids with hand-written serde impls, IndexMap for ordered
//! maps, thiserror and anyhow for errors, over several modules. A script of requests runs through it and each
//! response is printed as JSON, so the output can be compared with rustc's build.

mod router;

use ws_core::{error, model, store};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use model::Response;
use store::Store;

const SCRIPT: &[&str] = &[
    r#"POST /tasks {"title": "Write the parser", "priority": "high", "labels": ["core"], "due": "2026-01-10"}"#,
    r#"POST /tasks {"title": "Fix the flaky test", "labels": ["ci", "core"]}"#,
    r#"POST /tasks {"title": "Release notes", "priority": "low", "due": "2026-02-01"}"#,
    r#"POST /tasks {"title": "   "}"#,
    r#"POST /tasks {"title": "Typo", "colour": "red"}"#,
    r#"POST /tasks {"title": "Urgent page", "priority": "urgent", "labels": ["ops"], "due": "2025-12-30"}"#,
    "GET /tasks",
    "GET /tasks?status=todo&min=normal",
    r#"PATCH /tasks/5a5a0000-0000-4000-8000-000000000001 {"status": "in_progress", "addLabels": ["parser"]}"#,
    r#"PATCH /tasks/5a5a0000-0000-4000-8000-000000000002 {"status": "blocked"}"#,
    r#"PATCH /tasks/5a5a0000-0000-4000-8000-000000000001 {"status": "done", "priority": "normal"}"#,
    "GET /tasks/5a5a0000-0000-4000-8000-000000000001",
    "GET /tasks/5a5a0000-0000-4000-8000-0000000000ff",
    "GET /tasks/5a5a0000-0000-4000-8000-00000000000z",
    "DELETE /tasks/5a5a0000-0000-4000-8000-000000000003",
    "GET /summary?today=2026-01-15",
    "GET /summary?today=15/01/2026",
    "PUT /tasks",
    "not a request",
];

fn render(r: &Response) -> Result<String> {
    serde_json::to_string(r).context("serializing a response")
}

async fn run() -> Result<()> {
    let store = Store::default();
    let now = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap().and_hms_opt(9, 30, 0).unwrap();
    for (i, line) in SCRIPT.iter().enumerate() {
        let now = now + chrono::Duration::minutes(i as i64);
        let Some(req) = router::parse(line) else {
            println!("{i:2} unparsable request");
            continue;
        };
        let resp = match router::route(&store, &req, now).await {
            Ok(r) => r,
            Err(e) => Response::Error { status: e.status(), message: e.to_string() },
        };
        println!("{i:2} {} {} -> {}", req.method, req.path, render(&resp)?);
    }
    let left = store.list(None, model::Priority::Low).await;
    println!("left: {}", left.iter().map(|t| t.title.as_str()).collect::<Vec<_>>().join(", "));
    Ok(())
}

/// Runs a future to its end on this thread. (Not `#[tokio::main]`: tokio's `rt` feature does not build with zustc yet
/// (mizchi/zust#743). Not the futures crates either: with `futures`, its extension traits shadow inherent methods in
/// zustc (mizchi/zust#1337), and with `futures-executor` too the graph of crates hits mizchi/zust#1344)
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    struct Wake;
    impl std::task::Wake for Wake {
        fn wake(self: std::sync::Arc<Self>) {}
    }
    let waker = std::task::Waker::from(std::sync::Arc::new(Wake));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

// (`fn main()`, not `fn main() -> Result<()>` (anyhow's alias), which zustc rejects (mizchi/zust#1343))
fn main() {
    if let Err(e) = block_on(run()) {
        println!("error: {e:#}");
        std::process::exit(1);
    }
    println!("{}", model::Task::describe());
    println!("{}", model::Status::describe());
    println!("{}", model::Priority::describe());
    println!("done");
}
