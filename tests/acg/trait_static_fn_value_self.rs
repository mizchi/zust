// A trait's associated fn without `self` passed as a value (`Word::broadcast`): its `Self` is decided by where the
// result goes, not by its first parameter's type (aes 0.9.4's soft backend, `self.rk.map(Word::broadcast)` into a
// `[u64; 88]` field, #2142)
trait Word: Sized {
    fn broadcast(k: u16) -> Self;
}

impl Word for u16 {
    fn broadcast(k: u16) -> u16 {
        k
    }
}

impl Word for u64 {
    fn broadcast(k: u16) -> u64 {
        k as u64 * 0x0001_0001_0001_0001
    }
}

trait W {
    fn b(k: u16) -> Self;
}

impl W for u16 {
    fn b(k: u16) -> u16 {
        k
    }
}

impl W for u64 {
    fn b(k: u16) -> u64 {
        k as u64 + 1000
    }
}

// (only one impl, of a type that is not the parameter's)
trait One {
    fn one(k: u16) -> Self;
}

impl One for u64 {
    fn one(k: u16) -> u64 {
        k as u64 + 2000
    }
}

// (no impl for the first parameter's type)
trait Two {
    fn two(k: u8, j: u16) -> Self;
}

impl Two for u16 {
    fn two(k: u8, j: u16) -> u16 {
        k as u16 + j
    }
}

impl Two for u64 {
    fn two(k: u8, j: u16) -> u64 {
        k as u64 + j as u64 + 1000
    }
}

fn ap<T, U>(t: T, f: impl FnOnce(T) -> U) -> U {
    f(t)
}

fn ap2<U>(f: impl FnOnce(u8, u16) -> U) -> U {
    f(0, 1)
}

const KEYS: usize = 3;

struct Backend {
    narrow: [u16; KEYS],
    wide: [u64; KEYS],
}

impl Backend {
    fn new(narrow: [u16; KEYS]) -> Backend {
        let wide = narrow.map(Word::broadcast);
        Backend { narrow, wide }
    }
}

fn main() {
    let rk = [1u16, 2];
    let wide: [u64; 2] = rk.map(Word::broadcast);
    println!("{:x?}", wide);
    let same: [u16; 2] = rk.map(Word::broadcast);
    println!("{:?}", same);

    let r: [u64; 2] = [1u16, 2].map(W::b);
    println!("{:?}", r);
    let r: Vec<u64> = vec![1u16, 2].into_iter().map(W::b).collect();
    println!("{:?}", r);
    let r: u64 = ap(1u16, W::b);
    println!("{}", r);
    let r: [u64; 2] = [1u16, 2].map(One::one);
    println!("{:?}", r);
    let r: u64 = ap2(Two::two);
    println!("{}", r);
    let r: Option<u64> = Some(1u16).map(W::b);
    println!("{:?}", r);
    let f: fn(u16) -> u64 = W::b;
    println!("{}", f(1));
    let r: [u64; 2] = [1u16, 2].map(|k| W::b(k));
    println!("{:?} {:?} {:?}", r, [1u16, 2].map(<u64 as W>::b), [1u16, 2].map(u64::b));

    let b = Backend::new([1, 2, 3]);
    println!("{:?} {:x?}", b.narrow, b.wide);
}
