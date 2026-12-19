// Debug texts of std's locks, cells, channels and thread handles, as std writes them, through a generic bound and a
// derive: a Mutex with its data or `"<locked>"` while held, a OnceCell / OnceLock before and after a value is set, a
// ManuallyDrop, an UnsafeCell and a channel's ends and a JoinHandle, whatever they hold, and the `{:#?}` forms; and
// an UnsafeCell made by Default
use std::cell::{OnceCell, UnsafeCell};
use std::fmt::Debug;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, OnceLock};

fn show<T: Debug>(x: &T) -> String {
    format!("{:?}", x)
}

fn dflt<T: Default>() -> T {
    T::default()
}

#[derive(Debug)]
struct S {
    m: Mutex<u8>,
    o: OnceCell<u8>,
    d: ManuallyDrop<String>,
}

fn main() {
    let m = Mutex::new(3u8);
    println!("{}", show(&m));
    {
        let _g = m.lock().unwrap();
        println!("{}", show(&m));
    }
    let o: OnceCell<u8> = OnceCell::new();
    println!("{}", show(&o));
    let _ = o.set(4);
    println!("{}", show(&o));
    let l: OnceLock<String> = OnceLock::new();
    println!("{}", show(&l));
    let _ = l.set("x".to_string());
    println!("{:?}", l);
    println!("{}", show(&ManuallyDrop::new(7u8)));
    println!("{}", show(&UnsafeCell::new(1u8)));
    let (tx, rx) = std::sync::mpsc::channel::<u8>();
    println!("{} {}", show(&tx), show(&rx));
    let h = std::thread::spawn(|| 1u8);
    println!("{}", show(&h));
    let _ = h.join();
    let a = Arc::new(Mutex::new(Some(2u8)));
    println!("{:?}", a);
    let s = S { m: Mutex::new(1), o: OnceCell::new(), d: ManuallyDrop::new("q".to_string()) };
    println!("{:?}", s);
    println!("{:#?}", m);
    let u: UnsafeCell<u8> = dflt();
    println!("{}", u.into_inner());
    let p: OnceCell<u8> = OnceCell::new();
    let _ = p.set(9);
    println!("{:#?} {:#?}", p, ManuallyDrop::new(1u8));
}
