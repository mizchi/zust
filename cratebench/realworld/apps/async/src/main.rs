//! Async code the way applications write it: async fns calling async fns, spawned tasks, channels (futures' mpsc,
//! tokio's oneshot and watch), a shared `Mutex`, select, and futures' combinators (streams, then, fold, select). One thread,
//! so the output is the same every run. The work is the async lowering (state machines for every async fn and block)
//! and the generic code of tokio and futures.
//!
//! (The executor is futures' `LocalPool`, not tokio's runtime (`#[tokio::main]` and its spawn): tokio's `rt` feature
//! does not build with zustc yet (mizchi/zust#743). Built by zustc, the program crashes at its start: LocalPool makes
//! its queue with `Default::default()`, an `Rc`, and zustc's `Rc::default()` is broken (mizchi/zust#1338).
//! bench/realworld.py measures its build all the same, and reports the run as failing)

use futures::channel::mpsc;
use futures::executor::LocalPool;
use futures::future::{BoxFuture, RemoteHandle};
use futures::stream::{self, StreamExt};
use futures::task::LocalSpawnExt;
use futures::SinkExt;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::sync::{oneshot, watch, Mutex, RwLock, Semaphore};

// (futures' mpsc, not tokio's: the code tokio's mpsc reaches when it receives does not build with zustc yet
// (mizchi/zust#743))
type Spawner = futures::executor::LocalSpawner;

fn spawn<F: Future + 'static>(sp: &Spawner, f: F) -> RemoteHandle<F::Output> {
    sp.spawn_local_with_handle(f).unwrap()
}

/// Gives the other tasks a turn (what tokio's yield_now does on its runtime)
struct YieldNow(bool);

impl Future for YieldNow {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

fn yield_now() -> YieldNow {
    YieldNow(false)
}

#[derive(Debug, Clone)]
enum Job {
    Hash(String),
    Sum(Vec<u64>),
    Fib(u32),
    Stop,
}

#[derive(Debug)]
struct Done {
    worker: usize,
    job: String,
    value: u64,
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

async fn fib(n: u32) -> u64 {
    let (mut a, mut b) = (0u64, 1u64);
    for i in 0..n {
        if i % 16 == 0 {
            yield_now().await;
        }
        let t = a.wrapping_add(b);
        a = b;
        b = t;
    }
    a
}

async fn run_job(job: &Job) -> Option<(String, u64)> {
    match job {
        Job::Hash(s) => Some((format!("hash {s}"), fnv(s))),
        Job::Sum(v) => {
            let mut total = 0;
            for x in v {
                total += *x;
                yield_now().await;
            }
            Some((format!("sum of {}", v.len()), total))
        }
        Job::Fib(n) => Some((format!("fib {n}"), fib(*n).await)),
        Job::Stop => None,
    }
}

async fn worker(id: usize, rx: Arc<Mutex<mpsc::Receiver<Job>>>, mut out: mpsc::Sender<Done>, stats: Arc<RwLock<BTreeMap<usize, u32>>>) {
    // (the lock by reference: through the `Arc`, `stats.write()` is futures' AsyncWriteExt::write in zustc, a false
    // E0596: extension traits shadow inherent methods (mizchi/zust#1337))
    let stats: &RwLock<BTreeMap<usize, u32>> = &stats;
    loop {
        let job = {
            let mut guard = rx.lock().await;
            guard.next().await
        };
        let Some(job) = job else { break };
        match run_job(&job).await {
            Some((name, value)) => {
                *stats.write().await.entry(id).or_insert(0) += 1;
                if out.send(Done { worker: id, job: name, value }).await.is_err() {
                    break;
                }
            }
            None => break,
        }
    }
}

async fn pool(sp: &Spawner) -> Vec<Done> {
    let (mut job_tx, job_rx) = mpsc::channel::<Job>(4);
    let (done_tx, mut done_rx) = mpsc::channel::<Done>(16);
    let job_rx = Arc::new(Mutex::new(job_rx));
    // (the map's type named: zustc does not infer it from the workers' parameter type yet (mizchi/zust#1348))
    let stats = Arc::new(RwLock::new(BTreeMap::<usize, u32>::new()));
    let mut handles = vec![];
    for id in 0..3 {
        handles.push(spawn(sp, worker(id, job_rx.clone(), done_tx.clone(), stats.clone())));
    }
    drop(done_tx);
    let jobs = vec![
        Job::Hash("alpha".into()),
        Job::Sum((1..=100).collect()),
        Job::Fib(50),
        Job::Hash("beta".into()),
        Job::Fib(90),
        Job::Sum(vec![7; 33]),
        Job::Hash("gamma".into()),
    ];
    let producer = spawn(sp, async move {
        for j in jobs {
            job_tx.send(j).await.unwrap();
        }
        for _ in 0..3 {
            job_tx.send(Job::Stop).await.unwrap();
        }
    });
    let mut done = vec![];
    while let Some(d) = done_rx.next().await {
        done.push(d);
    }
    producer.await;
    for h in handles {
        h.await;
    }
    let s = RwLock::read(&stats).await;
    println!("pool: {} results from {} workers", done.len(), s.len());
    done.sort_by(|a, b| a.job.cmp(&b.job));
    done
}

/// Polls every future of the list in turn until all are done, and gives their outputs in the list's order
struct JoinList<F: Future> {
    fs: Vec<F>,
    out: Vec<Option<F::Output>>,
}

impl<F: Future + Unpin> Future for JoinList<F>
where
    F::Output: Unpin,
{
    type Output = Vec<F::Output>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        let mut pending = false;
        for (f, o) in this.fs.iter_mut().zip(this.out.iter_mut()) {
            if o.is_none() {
                match Pin::new(f).poll(cx) {
                    Poll::Ready(v) => *o = Some(v),
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            return Poll::Pending;
        }
        Poll::Ready(this.out.drain(..).map(|o| o.unwrap()).collect())
    }
}

fn join_list<F: Future + Unpin>(fs: Vec<F>) -> JoinList<F> {
    let out = fs.iter().map(|_| None).collect();
    JoinList { fs, out }
}

async fn push<T>(mut v: Vec<T>, x: T) -> Vec<T> {
    v.push(x);
    v
}

async fn request(id: u32) -> Result<String, String> {
    yield_now().await;
    if id % 5 == 0 {
        Err(format!("request {id} failed"))
    } else {
        Ok(format!("response {id}"))
    }
}

// (Box::pin, not `async move { .. }.boxed()`: FutureExt::boxed's result keeps its `T` in zustc (mizchi/zust#1347))
fn boxed_countdown(n: u32) -> BoxFuture<'static, u32> {
    Box::pin(async move {
        if n == 0 {
            0
        } else {
            n + boxed_countdown(n - 1).await
        }
    })
}

// (futures' select, not `tokio::select!`: its expansion reaches `tokio::macros::support::poll_fn`, a path zustc does not
// resolve yet (mizchi/zust#1345))
async fn with_timeout_like(rx: oneshot::Receiver<u32>, mut stop: watch::Receiver<bool>) -> String {
    let changed = Box::pin(stop.changed());
    match futures::future::select(rx, changed).await {
        futures::future::Either::Left((v, _)) => format!("got {}", v.unwrap_or(0)),
        futures::future::Either::Right(_) => "stopped".to_string(),
    }
}

async fn limited(sem: Arc<Semaphore>, i: u32) -> u32 {
    let _permit = sem.acquire().await.unwrap();
    yield_now().await;
    i * i
}

async fn run(sp: Spawner) {
    for d in pool(&sp).await {
        println!("  {} = {} (worker set {})", d.job, d.value, d.worker < 3);
    }

    // (join over futures in a list, not futures' join_all: it collects them into a FuturesOrdered, whose FromIterator zustc
    // does not find for an async fn's future yet (mizchi/zust#1347))
    let all = join_list((1..=10).map(|i| Box::pin(request(i))).collect()).await;
    let ok = all.iter().filter(|r| r.is_ok()).count();
    println!("join_all: {ok} ok, {} err", all.len() - ok);

    // (folded into a Vec by a function named with its type, then Result's FromIterator; and `1..=4u32`: zustc does not
    // normalize the `Self::Item` / `Self::Ok` of StreamExt::collect and TryStreamExt::try_collect, nor infer `push`'s `T`
    // from fold's closure type, nor the range's integer type from `then(request)` yet (mizchi/zust#1348))
    let collected: Result<Vec<String>, String> = stream::iter(1..=4u32).then(request).fold(Vec::new(), push::<Result<String, String>>).await.into_iter().collect();
    println!("try_collect: {:?}", collected.map(|v| v.len()));
    let failed: Result<Vec<String>, String> = stream::iter(1..=6u32).then(request).fold(Vec::new(), push::<Result<String, String>>).await.into_iter().collect();
    println!("try_collect: {:?}", failed);

    // (then and fold, not map, buffered and filter: those call their closures through futures' own `FnMut1::call_mut`,
    // which zustc takes for std's unstable `FnMut::call_mut` (mizchi/zust#1337); and `buffered` makes zustc
    // panic while it writes its build cache (mizchi/zust#1349))
    let squares: Vec<u32> = stream::iter(1..=8u32).then(|i| async move { i * i }).fold(Vec::new(), push::<u32>).await;
    println!("squares: {squares:?}");
    let evens: u32 = stream::iter(1..=20u32).fold(0, |a, i| async move { if i % 2 == 0 { a + i } else { a } }).await;
    println!("fold: {evens}");

    println!("boxed recursion: {}", boxed_countdown(20).await);

    let (tx, rx) = oneshot::channel();
    let (_stop_tx, stop_rx) = watch::channel(false);
    spawn(&sp, async move {
        tx.send(42).unwrap();
    })
    .forget();
    println!("select: {}", with_timeout_like(rx, stop_rx).await);
    let (_tx2, rx2) = oneshot::channel::<u32>();
    let (stop_tx, stop_rx) = watch::channel(false);
    spawn(&sp, async move {
        stop_tx.send(true).unwrap();
    })
    .forget();
    println!("select: {}", with_timeout_like(rx2, stop_rx).await);

    let sem = Arc::new(Semaphore::new(2));
    let tasks: Vec<_> = (1..=6).map(|i| spawn(&sp, limited(sem.clone(), i))).collect();
    // (`0u32`: zustc settles a bare `0` as i32 before it sees `total += t.await` (mizchi/zust#1348))
    let mut total = 0u32;
    for t in tasks {
        total += t.await;
    }
    println!("semaphore: {total}");

    let shared = Arc::new(Mutex::new(Vec::new()));
    let writers: Vec<_> = (0..4)
        .map(|i| {
            let shared = shared.clone();
            spawn(&sp, async move {
                for j in 0..3 {
                    shared.lock().await.push(i * 10 + j);
                    yield_now().await;
                }
            })
        })
        .collect();
    for w in writers {
        w.await;
    }
    let mut v = shared.lock().await.clone();
    v.sort();
    println!("mutex: {} values, sum {}", v.len(), v.iter().sum::<i32>());
}

fn main() {
    let mut pool = LocalPool::new();
    let sp = pool.spawner();
    pool.run_until(run(sp));
    println!("done");
}
