use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Loud(u32);
impl Drop for Loud {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

trait Speak: Send + Sync {
    fn say(&self) -> String;
}
impl Speak for Loud {
    fn say(&self) -> String {
        format!("loud {}", self.0)
    }
}

struct Registry {
    seen: Mutex<Vec<Weak<Loud>>>,
}

#[derive(Clone, Debug, Default)]
struct Holder {
    w: Weak<u32>,
    n: u8,
}

fn is_send_sync<T: Send + Sync>(_: &T) {}
fn take_clone<T: Clone>(t: &T) -> T {
    t.clone()
}

fn default_value<T: Default>() -> T {
    T::default()
}

fn main() {
    assert!(default_value::<Weak<u8>>().upgrade().is_none());
    assert!(std::sync::Weak::<u8>::new().upgrade().is_none());
    let a = Arc::new(5);
    println!("{} {}", Arc::strong_count(&a), Arc::weak_count(&a));
    let w = Arc::downgrade(&a);
    let w2 = Weak::clone(&w);
    is_send_sync(&w);
    println!("{} {} {} {}", Arc::strong_count(&a), Arc::weak_count(&a), w.strong_count(), w.weak_count());
    println!("{:?} {:?}", w.upgrade(), w);
    drop(w2);
    println!("{} {}", Arc::weak_count(&a), w.ptr_eq(&Arc::downgrade(&a)));
    drop(a);
    println!("{:?} {} {}", w.upgrade(), w.strong_count(), w.weak_count());

    let n: Weak<()> = Weak::new();
    println!("{:?} {} {}", n.upgrade(), n.strong_count(), n.weak_count());
    let h = Holder::default();
    let h2 = take_clone(&h);
    println!("{:?} {:?} {}", h, h2.w.upgrade(), h2.n);

    // tokio's signal handle: Weak<()> with strong_count
    let alive = Arc::new(());
    let handle: Weak<()> = Arc::downgrade(&alive);
    println!("{}", handle.strong_count() > 0);
    drop(alive);
    println!("{}", handle.strong_count() > 0);

    // get_mut / try_unwrap / into_inner / make_mut with weak ones
    let mut g = Arc::new(10);
    println!("{:?}", Arc::get_mut(&mut g).map(|v| *v));
    let gw = Arc::downgrade(&g);
    println!("{:?}", Arc::get_mut(&mut g).map(|v| *v));
    println!("{:?} {:?}", Arc::try_unwrap(g), gw.upgrade());
    let i = Arc::new(String::from("in"));
    let iw = Arc::downgrade(&i);
    println!("{:?} {:?}", Arc::into_inner(i), iw.upgrade());

    // unsized
    let s: Arc<dyn Speak> = Arc::new(Loud(2));
    let sw: Weak<dyn Speak> = Arc::downgrade(&s);
    println!("{}", sw.upgrade().unwrap().say());
    drop(s);
    println!("{} drops={}", sw.upgrade().is_none(), DROPS.load(Ordering::SeqCst));
    let t: Arc<str> = Arc::from("text");
    let tw = Arc::downgrade(&t);
    println!("{:?}", tw.upgrade());

    // threads: upgrade races with the last drop; each value drops once
    let reg = Arc::new(Registry { seen: Mutex::new(vec![]) });
    let mut hs = vec![];
    for k in 0..8u32 {
        let reg = Arc::clone(&reg);
        hs.push(thread::spawn(move || {
            let mut live = 0usize;
            for j in 0..200u32 {
                let v = Arc::new(Loud(k * 1000 + j));
                let wk = Arc::downgrade(&v);
                reg.seen.lock().unwrap().push(wk.clone());
                let t = thread::spawn(move || wk.upgrade().map(|a| a.0).is_some());
                drop(v);
                if t.join().unwrap() {
                    live += 1;
                }
            }
            live
        }));
    }
    let lives: usize = hs.into_iter().map(|h| h.join().unwrap()).sum();
    let seen = reg.seen.lock().unwrap();
    println!("made {} still {} live<=made {}", seen.len(), seen.iter().filter(|w| w.upgrade().is_some()).count(), lives <= seen.len());
    println!("drops={}", DROPS.load(Ordering::SeqCst));

    // many threads upgrading one value while it is dropped
    let shared = Arc::new(Loud(9));
    let ws: Vec<Weak<Loud>> = (0..8).map(|_| Arc::downgrade(&shared)).collect();
    let hs: Vec<_> = ws
        .into_iter()
        .map(|w| {
            thread::spawn(move || {
                let mut got = 0u32;
                for _ in 0..1000 {
                    if let Some(a) = w.upgrade() {
                        got += a.0 / 9;
                    }
                }
                got
            })
        })
        .collect();
    drop(shared);
    let total: u32 = hs.into_iter().map(|h| h.join().unwrap()).sum();
    println!("{} drops={}", total <= 8000, DROPS.load(Ordering::SeqCst));
}
