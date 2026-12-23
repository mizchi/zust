// An Option of a payload with spare bit patterns (a niche: outside a fieldless enum's discriminants, a bool's 2, past
// char::MAX) stores None in one of them, as rustc lays it out: tracing-core's LevelFilter is a usize and its
// constants transmute it (#2284).
use std::cell::Cell;
use std::collections::HashMap;
use std::mem::{discriminant, size_of, transmute};
use std::sync::atomic::{AtomicUsize, Ordering};

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum LevelInner {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Level(LevelInner);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct LevelFilter(Option<Level>);

impl LevelFilter {
    const OFF: LevelFilter = LevelFilter(None);
    const INFO: LevelFilter = LevelFilter(Some(Level(LevelInner::Info)));
    const OFF_USIZE: usize = unsafe { transmute(LevelFilter::OFF) };
    const INFO_USIZE: usize = unsafe { transmute::<LevelFilter, usize>(LevelFilter::INFO) };

    fn from_usize(u: usize) -> Option<LevelFilter> {
        match u {
            0 => Some(LevelFilter(Some(Level(LevelInner::Trace)))),
            2 => Some(LevelFilter::INFO),
            Self::OFF_USIZE => Some(LevelFilter::OFF),
            _ => None,
        }
    }
}

static MAX_LEVEL: AtomicUsize = AtomicUsize::new(LevelFilter::OFF_USIZE);

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Three {
    A,
    B,
    C,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(i8)]
enum Signed {
    Low = -1,
    Zero = 0,
    High = 1,
}

#[derive(Clone, Debug, PartialEq)]
enum Tagged {
    X(u8),
    Y(u16),
}

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    a: u32,
    b: bool,
    c: char,
}

// (an Option<String> field's tag is the niche: serde's derive reads a missing `#[serde(default)]` field as
// `Default::default()` through an `Option<Option<Address>>`)
#[derive(Clone, Debug, Default, PartialEq)]
struct Address {
    line1: String,
    line2: Option<String>,
    city: String,
}

fn address(i: u32) -> Result<Option<Address>, String> {
    if i == 0 { Ok(Some(Address { line1: "a".into(), line2: None, city: "c".into() })) } else { Ok(None) }
}

fn billing(keys: &[u32]) -> Result<Option<Address>, String> {
    let mut billing: Option<Option<Address>> = None;
    for &k in keys {
        if billing.is_some() {
            return Err("duplicate field".into());
        }
        billing = Some(address(k)?);
    }
    Ok(match billing {
        Some(value) => value,
        None => Default::default(),
    })
}

struct Loud(&'static str, bool);

impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn pick(i: usize) -> Option<Level> {
    match i {
        0 => None,
        1 => Some(Level(LevelInner::Trace)),
        _ => Some(Level(LevelInner::Error)),
    }
}

fn bits<T: Copy, const N: usize>(value: T) -> [u8; N] {
    assert_eq!(size_of::<T>(), N);
    unsafe { std::mem::transmute_copy(&value) }
}

// The empty variant can come last and may itself contain zero-sized fields.
enum Slot<T> { Occupied(usize, T), Vacant((), [u8; 0]) }
enum Only { Value(u32) }
static EMPTY_SLOT: Slot<&'static i32> = Slot::Vacant((), []);
static FULL_SLOT: Slot<&'static i32> = Slot::Occupied(9, &42);
static SINGLE: Only = Only::Value(781);
fn main() {
    assert_eq!(std::mem::size_of::<Slot<&i32>>(), std::mem::size_of::<(usize, &i32)>());
    assert_eq!(std::mem::size_of::<Only>(), 4);
    assert!(matches!(EMPTY_SLOT, Slot::Vacant(..)));
    assert!(matches!(FULL_SLOT, Slot::Occupied(9, &42)));
    assert!(matches!(SINGLE, Only::Value(781)));
    let mut slot = Slot::Occupied(3, Box::new(42));
    assert_eq!(std::mem::size_of_val(&slot), 2 * std::mem::size_of::<usize>());
    if let Slot::Occupied(n, ref b) = slot { assert_eq!(n + **b, 45); } else { panic!() }
    slot = Slot::Vacant((), []);
    assert!(matches!(slot, Slot::Vacant(..)));

    // sizes
    println!("{} {} {}", size_of::<Option<LevelInner>>(), size_of::<Option<Level>>(), size_of::<LevelFilter>());
    println!(
        "{} {} {} {}",
        size_of::<Option<bool>>(),
        size_of::<Option<char>>(),
        size_of::<Option<Option<bool>>>(),
        size_of::<Option<Option<Option<bool>>>>()
    );
    println!("{} {} {}", size_of::<Option<Three>>(), size_of::<Option<Signed>>(), size_of::<Option<std::cmp::Ordering>>());
    println!("{} {} {}", size_of::<Option<Tagged>>(), size_of::<Option<Option<u8>>>(), size_of::<Option<Pair>>());
    println!("{} {} {}", size_of::<Option<[bool; 3]>>(), size_of::<Option<(u8, bool)>>(), size_of::<Option<(String, bool)>>());
    // (a cell hides its contents' niche, as std's UnsafeCell does)
    println!("{} {}", size_of::<Option<Cell<bool>>>(), size_of::<Option<std::sync::atomic::AtomicBool>>());

    // tracing-core's constants and its run-time transmutes
    println!("{} {}", LevelFilter::OFF_USIZE, LevelFilter::INFO_USIZE);
    println!("{}", MAX_LEVEL.load(Ordering::Relaxed) == LevelFilter::OFF_USIZE);
    MAX_LEVEL.store(LevelFilter::INFO_USIZE, Ordering::Relaxed);
    println!("{:?}", LevelFilter::from_usize(MAX_LEVEL.load(Ordering::Relaxed)));
    for f in [LevelFilter::OFF, LevelFilter::INFO, LevelFilter(Some(Level(LevelInner::Trace)))] {
        let u: usize = unsafe { transmute(f) };
        println!("{:?} {} {} {:?}", f, u, f == LevelFilter::OFF, LevelFilter::from_usize(u));
    }

    // None's bits
    println!("{:?} {:?} {:?}", bits::<_, 1>(None::<bool>), bits::<_, 1>(Some(None::<bool>)), bits::<_, 1>(None::<Option<bool>>));
    println!("{:?} {:?}", bits::<_, 1>(None::<Option<Option<bool>>>), bits::<_, 1>([Some(true), Some(false)][1]));
    println!("{:?} {:?}", bits::<_, 4>(None::<char>), bits::<_, 4>(Some('A')));
    println!("{:?} {:?}", bits::<_, 1>(None::<Three>), bits::<_, 1>(None::<Signed>));
    println!("{:?} {:?}", bits::<_, 1>(None::<std::cmp::Ordering>), bits::<_, 1>(None::<Option<std::cmp::Ordering>>));
    let none: usize = unsafe { transmute(None::<LevelInner>) };
    println!("{:?}", none.to_le_bytes());
    let r: Option<bool> = unsafe { transmute(2u8) };
    let t: Option<bool> = unsafe { transmute(1u8) };
    println!("{:?} {:?}", r, t);

    // the operations on such an Option
    let mut m = HashMap::new();
    for i in 0..3 {
        m.insert(pick(i), i);
    }
    let mut keys: Vec<_> = m.keys().cloned().collect();
    keys.sort();
    println!("{:?} {:?} {:?}", keys, m.get(&None), m.get(&pick(2)));
    let mut v = vec![Some(Level(LevelInner::Warn)), None, Some(Level(LevelInner::Debug))];
    v.sort();
    println!("{:?} {:?} {:?}", v, v.iter().max(), v.iter().min());
    println!("{} {}", discriminant(&pick(0)) == discriminant(&pick(1)), discriminant(&pick(1)) == discriminant(&pick(2)));
    let p = Some(Pair { a: 7, b: true, c: 'z' });
    if let Some(Pair { a, b, c }) = &p {
        println!("{a} {b} {c}");
    }
    let q: Option<Pair> = None;
    println!("{:?} {:?} {} {}", p.clone(), q, p == q, p.is_some());
    for t in [Some(Tagged::Y(300)), Some(Tagged::X(9)), None] {
        match t {
            Some(Tagged::X(n)) => println!("x{n}"),
            Some(Tagged::Y(n)) => println!("y{n}"),
            None => println!("none"),
        }
    }
    let chars: Vec<Option<char>> = "a\u{e9}z".chars().map(Some).chain(std::iter::once(None)).collect();
    println!("{:?} {}", chars, chars.iter().filter(|c| c.is_some()).count());
    let o: Option<Option<Option<bool>>> = Some(Some(None));
    println!("{:?} {:?} {:?}", o, o.flatten(), o.flatten().flatten());
    let mut x = Some(LevelInner::Info);
    let taken = x.take();
    println!("{:?} {:?}", taken, x);
    println!("{:?}", x.get_or_insert(LevelInner::Trace));
    println!("{:?} {:?}", x.replace(LevelInner::Error), x);
    println!("{:?}", Some(Three::C).map(|t| t as u8).unwrap_or(9));
    println!("{:?}", [Signed::Low, Signed::Zero, Signed::High].map(Some));

    // the default of such an Option is None
    let cases: [&[u32]; 3] = [&[], &[0], &[1]];
    for keys in cases {
        let b = billing(keys).unwrap();
        println!("{:?} {}", b, b.is_some());
    }
    let d: Option<Address> = Default::default();
    let mut t = Some(Address::default());
    let taken = std::mem::take(&mut t);
    let n: Option<Option<Address>> = None;
    println!("{:?} {:?} {:?} {:?} {:?}", d, t, taken.is_some(), n, Some(None::<Address>).unwrap_or_default());
    let defaults: (Option<bool>, Option<char>, Option<LevelInner>, Option<Option<bool>>) = Default::default();
    println!("{:?}", defaults);

    // a payload that needs dropping: None drops nothing, Some drops once
    let mut owned: Vec<Option<(String, bool)>> = vec![Some(("a".to_string(), true)), None, Some(("b".to_string(), false))];
    println!("{:?}", owned);
    let first = owned[0].take();
    println!("{:?} {:?}", first, owned);
    owned.retain(|o| o.is_some());
    println!("{}", owned.len());
    let loud = vec![Some(Loud("one", true)), None, Some(Loud("two", false))];
    for item in &loud {
        println!("{}", item.as_ref().map_or("none", |l| if l.1 { "yes" } else { "no" }));
    }
    let moved = loud;
    let mut it = moved.into_iter();
    let kept = it.next();
    drop(it);
    println!("kept {}", kept.is_some());
    drop(kept);
    let mut slot: Option<Loud> = None;
    println!("{}", slot.is_none());
    slot = Some(Loud("three", true));
    let old = slot.replace(Loud("four", false));
    println!("{}", old.is_some());
    drop(old);
    println!("end");
}
