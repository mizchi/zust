// Fn pointers and raw pointers hash, order and format as core's impls do: a fn pointer or a thin raw pointer writes
// its address to the hasher with write_usize, a slice or str pointer then its length, and a NonNull the same as the
// raw pointer it holds; fn pointers and NonNulls order by address and format it in hex, and a fat raw pointer orders
// by its address and then its length. Through bounds, derives, the std collections and a `.hash(state)` called by name.
use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::ptr::NonNull;

fn foo() {}
fn bar() {}
fn twice(x: u8) -> u8 { x * 2 }

fn h<T: Hash>(t: &T) -> u64 {
    let mut s = DefaultHasher::new();
    t.hash(&mut s);
    s.finish()
}

fn words(ws: &[usize]) -> u64 {
    let mut s = DefaultHasher::new();
    for w in ws {
        s.write_usize(*w);
    }
    s.finish()
}

fn order<T: Ord>(a: T, b: T) -> Ordering { a.cmp(&b) }
fn shown<T: Debug>(t: T) -> String { format!("{:?}", t) }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct W {
    f: fn(),
    p: *const u8,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
struct N {
    n: NonNull<u8>,
}

fn main() {
    let x = 5u8;
    let xs = [1u8, 2, 3];
    let p: *const u8 = &x;
    let m: *mut u8 = &x as *const u8 as *mut u8;
    let a: fn() = foo;
    let b: fn() = bar;
    let t: fn(u8) -> u8 = twice;

    // the words the hasher gets
    println!("{}", h(&a) == words(&[a as usize]));
    println!("{}", h(&t) == words(&[t as usize]));
    println!("{}", h(&p) == words(&[p as usize]));
    println!("{}", h(&m) == words(&[m as usize]));
    let sp: *const [u8] = &xs[..];
    println!("{}", h(&sp) == words(&[sp as *const u8 as usize, 3]));
    let st: *const str = "hello";
    println!("{}", h(&st) == words(&[st as *const u8 as usize, 5]));
    let n = NonNull::from(&x);
    println!("{}", h(&n) == h(&p));
    println!("{}", h(&Some(n)) == h(&Some(p)));

    // `.hash(state)` called by name
    let mut s = DefaultHasher::new();
    a.hash(&mut s);
    p.hash(&mut s);
    sp.hash(&mut s);
    println!("{}", s.finish() == words(&[a as usize, p as usize, sp as *const u8 as usize, 3]));

    // ordering by address
    println!("{:?}", order(a, a));
    println!("{}", order(a, b) == order(b, a).reverse());
    println!("{}", (a < b) == ((a as usize) < (b as usize)));
    println!("{:?}", a.partial_cmp(&a));
    println!("{:?}", n.cmp(&NonNull::from(&x)));
    println!("{:?}", n.partial_cmp(&n));
    println!("{}", order(&xs[0] as *const u8, &xs[2] as *const u8) == Ordering::Less);
    // (a fat one by its address, then its length)
    let sp2: *const [u8] = &xs[..2];
    let mut fat = BTreeSet::new();
    fat.insert(sp);
    fat.insert(sp2);
    println!("{:?} {} {}", sp2.cmp(&sp), sp2 < sp, fat.len());

    // the hex address
    println!("{}", shown(a) == format!("{:p}", a as *const ()));
    println!("{}", shown(a).starts_with("0x"));
    println!("{}", shown((t, 1u8)).ends_with(", 1)"));

    // derives over the fields
    let w = W { f: a, p };
    let w2 = w;
    println!("{} {:?} {}", w == w2, w.cmp(&w2), h(&w) == words(&[a as usize, p as usize]));
    println!("{}", shown(w).starts_with("W { f: 0x"));
    println!("{}", N { n } == N { n: NonNull::from(&x) });
    println!("{}", h(&N { n }) == h(&p));

    // the std collections
    let mut hs = HashSet::new();
    hs.insert(a);
    hs.insert(b);
    hs.insert(a);
    let mut hm = HashMap::new();
    hm.insert(p, 1);
    hm.insert(p, 2);
    let mut bs = BTreeSet::new();
    bs.insert(n);
    bs.insert(NonNull::from(&x));
    let mut bm = BTreeMap::new();
    bm.insert(t, 1);
    bm.insert(t, 2);
    println!("{} {} {} {}", hs.len(), hm[&p], bs.len(), bm[&t]);
    let mut v = vec![b, a, b];
    v.sort();
    v.dedup();
    println!("{}", v.len());
}
