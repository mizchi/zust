// An `Arc<Mutex<dyn Obs + Send>>` coerced from an `Arc<Mutex<Sum>>`: each thread's lock reaches the object through
// the mutex's unsized tail, a `&mut self` method through the guard. `try_lock` too, and a guard held in a local. An
// `Arc<RwLock<dyn Obs + Send + Sync>>` the same way, and a lock of a slice. A RwLock's guards print their value.
use std::sync::{Arc, Mutex, RwLock};

trait Obs {
    fn notify(&mut self, v: u32);
    fn total(&self) -> u32;
}

struct Sum(u32);

impl Obs for Sum {
    fn notify(&mut self, v: u32) {
        self.0 += v;
    }
    fn total(&self) -> u32 {
        self.0
    }
}

struct Max(u32);

impl Obs for Max {
    fn notify(&mut self, v: u32) {
        self.0 = self.0.max(v);
    }
    fn total(&self) -> u32 {
        self.0
    }
}

fn main() {
    let o: Arc<Mutex<dyn Obs + Send>> = Arc::new(Mutex::new(Sum(0)));
    let hs: Vec<_> = (0..4)
        .map(|i| {
            let o = o.clone();
            std::thread::spawn(move || {
                o.lock().unwrap().notify(i + 1);
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    println!("threads {}", o.lock().unwrap().total());

    let m: Arc<Mutex<dyn Obs>> = Arc::new(Mutex::new(Max(1)));
    {
        let mut g = m.lock().unwrap();
        g.notify(6);
        println!("held {}", m.try_lock().is_err());
    }
    let free = m.try_lock().is_ok();
    println!("max {} {}", m.lock().unwrap().total(), free);

    let s = Arc::new(Mutex::new(Sum(3)));
    let d: Arc<Mutex<dyn Obs>> = s.clone();
    d.lock().unwrap().notify(4);
    let t = d.lock().unwrap().total();
    println!("shared {} {}", t, s.lock().unwrap().0);

    let rw: Arc<RwLock<dyn Obs + Send + Sync>> = Arc::new(RwLock::new(Sum(1)));
    let hs: Vec<_> = (0..3)
        .map(|i| {
            let rw = rw.clone();
            std::thread::spawn(move || {
                rw.write().unwrap().notify(i * 2);
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    {
        let r = rw.read().unwrap();
        println!("rwlock {} {} {}", r.total(), rw.try_write().is_err(), rw.try_read().is_ok());
    }
    {
        let mut g = rw.write().unwrap();
        g.notify(10);
    }
    println!("written {}", rw.read().unwrap().total());

    let bytes: Box<Mutex<[u8]>> = Box::new(Mutex::new([1u8, 2, 3]));
    bytes.lock().unwrap()[0] = 7;
    let words: Arc<RwLock<[u32]>> = Arc::new(RwLock::new([4, 5]));
    words.write().unwrap()[1] += 10;
    println!("slices {:?} {:?}", &*bytes.lock().unwrap(), &*words.read().unwrap());

    // (a guard prints its value)
    let names = RwLock::new(vec!["a", "b"]);
    println!("guards {:?} {:?}", names.read().unwrap(), Mutex::new(Some(2)).lock().unwrap());
    names.write().unwrap().push("c");
    println!("write {:?}", names.write().unwrap());
}
