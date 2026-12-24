// `Rc` / `Arc` from a `Box<T>` (std's `From<Box<T>>`), a trait object and a str too: the value moved into the
// shared allocation, not the Box itself put behind the pointer
use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    static DROPS: Cell<u32> = const { Cell::new(0) };
}

#[derive(Debug)]
struct Oops(u64, u64);
impl fmt::Display for Oops {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oops {} {}", self.0, self.1)
    }
}
impl Error for Oops {}
impl Drop for Oops {
    fn drop(&mut self) {
        DROPS.with(|d| d.set(d.get() + 1));
    }
}

struct Status {
    source: Option<Arc<dyn Error + Send + Sync + 'static>>,
}

fn wrap(err: Box<dyn Error + Send + Sync + 'static>) -> Status {
    let mut status = Status { source: None };
    status.source = Some(err.into());
    status
}

fn main() {
    let s = wrap(Box::new(Oops(7, 8)));
    let shared = s.source.unwrap();
    println!("{} {} {}", shared, Arc::strong_count(&shared), std::mem::size_of_val(&*shared));
    println!("{:?}", shared.downcast_ref::<Oops>().map(|o| o.0 + o.1));
    println!("drops {} count {}", DROPS.with(|d| d.get()), Arc::strong_count(&shared));
    drop(shared);
    println!("drops {}", DROPS.with(|d| d.get()));

    let e: Box<dyn Error + Send + Sync> = "bad".into();
    let a: Arc<dyn Error + Send + Sync> = e.into();
    println!("{a}");
    let e: Box<dyn Error> = Box::new(Oops(1, 2));
    let r = Rc::<dyn Error>::from(e);
    println!("{} {:?}", r, r.downcast_ref::<Oops>().map(|o| o.1));
    drop(r);
    println!("drops {}", DROPS.with(|d| d.get()));

    let s: Rc<str> = Box::<str>::from("hey").into();
    let empty: Arc<str> = String::new().into_boxed_str().into();
    let v: Arc<[u16]> = vec![3u16, 4].into_boxed_slice().into();
    let n: Arc<u32> = Box::new(5u32).into();
    println!("{s} [{empty}] {v:?} {n}");
}
