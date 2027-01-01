// Indexes, fields and methods of what a `Deref`, std's pointers and its guards give.
#![allow(dead_code, unused_variables, unused_assignments, unused_mut)]

use std::borrow::Cow;
use std::cell::{LazyCell, RefCell};
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut, Index};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock};

#[derive(Clone, Default)]
struct P {
    y: Vec<u8>,
    z: [Vec<u8>; 1],
    n: u8,
    m: HashMap<u8, Vec<u8>>,
}

fn p() -> P {
    P { y: vec![1], z: [vec![2]], n: 3, m: HashMap::from([(1, vec![4])]) }
}

/// A Deref with no DerefMut
struct R<T>(T);

impl<T> Deref for R<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

struct B<T>(T);

impl<T> Deref for B<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for B<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

struct Ix(Vec<String>);

impl Index<u8> for Ix {
    type Output = String;
    fn index(&self, i: u8) -> &String {
        &self.0[i as usize]
    }
}

fn v() -> Vec<String> {
    vec!["b".to_string()]
}

fn m() -> HashMap<&'static str, String> {
    HashMap::from([("k", "b".to_string())])
}

fn g<T>(x: T) -> T {
    x
}

/// Fields named as those of std's pointers and guards are
#[derive(Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct F {
    p: u8,
    m: u8,
    l: u8,
    poisoned: u8,
    panicking: u8,
    pointer: u8,
    value: u8,
    val: u8,
    v: Vec<u8>,
    len: u8,
    cap: u8,
    ptr: u8,
    lock: u8,
    poison: u8,
    inner: u8,
    data: u8,
    state: u8,
    cell: u8,
    init: u8,
    heap: u8,
}

fn f() -> F {
    F { m: 7, ..F::default() }
}

fn main() {
    println!("== what an index gives");
    {
        let x = R(v());
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = R([String::from("b")]);
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = R(m());
        println!("{}", x["k"].clone() + "a");
    }
    {
        let x = R(VecDeque::from(v()));
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = R(Ix(v()));
        let i = 0;
        println!("{}", x[i].clone() + "a");
        let j: u8 = i;
    }
    {
        let x = Rc::new(R(v()));
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = B(Box::new(v()));
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = B(&v());
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = RefCell::new(v());
        println!("{}", x.borrow()[0].clone() + "a");
    }
    {
        let x = Mutex::new(m());
        println!("{}", x.lock().unwrap()["k"].clone() + "a");
    }
    {
        let x = RwLock::new(R(v()));
        println!("{}", x.read().unwrap()[0].clone() + "a");
    }
    {
        let x = Pin::new(v());
        println!("{}", x[0].clone() + "a");
    }
    {
        let x: Cow<[String]> = Cow::Owned(v());
        println!("{}", x[0].clone() + "a");
    }
    {
        let x = LazyLock::new(|| v());
        println!("{}", x[0].clone() + "a");
    }
    {
        let mut x = B(vec![Vec::new()]);
        x[0].push(1u8);
        println!("{:?}", x.0);
    }
    {
        let mut x = B(vec![None]);
        x[0] = Some(1u8);
        println!("{:?}", x.0);
    }
    {
        let x = B(vec![0]);
        let s: u64 = x[0] + 1;
        println!("{}", s);
    }
    {
        let x = B(vec![1.5]);
        let s: f32 = x[0];
        println!("{}", s.abs());
    }
    {
        let x = B(vec!["b"]);
        println!("{}", x[0].to_string() + x[0]);
    }
    println!("== through pointers and guards");
    {
        let r = Rc::new(p());
        let q = &r.z[0];
        println!("{}", q.len());
        drop(r);
    }
    {
        let mut r = Rc::new(p());
        Rc::make_mut(&mut r).z[0].push(1);
        let q = r.clone();
        r = Rc::new(p());
        println!("{} {}", q.z[0].len(), r.z[0].len());
    }
    {
        let c = Mutex::new(p());
        c.lock().unwrap().z[0].push(1);
        c.lock().unwrap().m.get_mut(&1).unwrap().push(1);
        println!("{}", c.lock().unwrap().m[&1].len());
    }
    {
        let c = Rc::new(RefCell::new(p()));
        c.borrow_mut().z[0][0] = 7;
        c.borrow_mut().y[0] += 1;
        println!("{:?} {:?}", c.borrow().z, c.borrow().y);
    }
    {
        let r = Rc::new(vec![RefCell::new(1u8)]);
        *r[0].borrow_mut() = 2;
        println!("{:?}", r);
    }
    {
        let m = HashMap::from([(1u8, RefCell::new(vec![1u8]))]);
        m[&1].borrow_mut().push(2);
        println!("{:?}", m);
    }
    {
        let mut k = [1u8, 2];
        let mut x = B(&mut k);
        x[0] = 5;
        x[1..].reverse();
        println!("{:?}", k);
    }
    {
        let mut k = 1u8;
        let mut x = B(vec![&mut k as *mut u8]);
        unsafe { *x[0] = 3; }
        println!("{}", k);
    }
    {
        let mut x = B(&mut [1u8, 2][..]).0.len();
        println!("{}", x);
    }
    {
        fn f(mut g: MutexGuard<Vec<u8>>) -> usize { g.push(1); g[0] = 2; g.len() }
        let x = Mutex::new(vec![1u8]);
        println!("{}", f(x.lock().unwrap()));
    }
    {
        fn f<'a>(r: &'a Rc<P>) -> &'a Vec<u8> { &r.z[0] }
        println!("{}", f(&Rc::new(p())).len());
    }
    {
        fn f<'a>(r: R<&'a P>) -> &'a Vec<u8> { let k: &'a P = *r; &k.y }
        println!("{}", f(R(&p())).len());
    }
    println!("== a branch that returns");
    {
        fn f(n: u8) -> u8 { let a: u8 = if n == 2 { return 1 } else { g(9) }; a }
        println!("{} {}", f(1), f(2));
    }
    {
        fn f(n: u8) -> u8 { if n == 2 { return 1 } else { g(9) } }
        println!("{} {}", f(1), f(2));
    }
    {
        fn f(n: u8) -> u8 { let mut a = 0u8; loop { a += if n > a { break } else if n == 7 { continue } else { g(9) }; if a > 9 { return a } } a }
        println!("{} {}", f(1), f(0));
    }
    {
        fn f(n: Option<u8>) -> [u8; 1] { [if let None = n { return [0] } else { g(9) }] }
        println!("{:?} {:?}", f(None), f(Some(1)));
    }
    {
        fn f(n: u8) -> Vec<u8> { let v = if n == 0 { return vec![1] } else { Vec::new() }; v }
        println!("{:?} {:?}", f(0), f(1));
    }
    println!("== fields of the guarded value");
    {
        let x = Mutex::new(f());
        let mut g = x.lock().unwrap();
        g.p = 1;
        g.m += 1;
        g.l = 2;
        g.poisoned = 3;
        g.panicking = 4;
        g.lock = 1;
        g.poison = 5;
        g.v.push(1);
        println!("{:?} {} {} {} {}", *g, g.p, g.m, g.poisoned, g.panicking);
    }
    {
        let x = RwLock::new(f());
        let mut g = x.write().unwrap();
        g.p = 1;
        g.m += 1;
        g.l = 2;
        g.poisoned = 3;
        g.panicking = 4;
        g.lock = 1;
        g.poison = 5;
        g.v.push(1);
        println!("{:?} {} {} {} {}", *g, g.p, g.m, g.poisoned, g.panicking);
    }
    {
        let x = RwLock::new(f());
        let g = x.read().unwrap();
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.poisoned, g.panicking, g.lock);
    }
    {
        let g = Rc::new(f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.poisoned, g.panicking, g.ptr);
    }
    {
        let g = Arc::new(f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.poisoned, g.panicking, g.ptr);
    }
    {
        let mut g = Pin::new(Box::new(f()));
        g.pointer = 4;
        g.p = 1;
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.pointer, g.panicking, g.ptr);
    }
    {
        let mut k = f();
        let mut g = Pin::new(&mut k);
        g.pointer = 4;
        g.p = 1;
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.pointer, g.panicking, g.ptr);
    }
    {
        let mut g = ManuallyDrop::new(f());
        g.value = 4;
        g.p = 1;
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.value, g.val, g.v.len());
    }
    {
        let x = RefCell::new(f());
        let mut g = x.borrow_mut();
        g.value = 4;
        g.p = 1;
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.value, g.val, g.v.len());
    }
    {
        let g = LazyLock::new(|| f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.cell, g.init, g.val, g.v.len());
    }
    {
        let g = LazyCell::new(|| f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.cell, g.init, g.val, g.state);
    }
    {
        let mut h = BinaryHeap::from([f()]);
        { let mut g = h.peek_mut().unwrap(); g.heap = 1; g.p = 2; println!("{} {} {} {} {} {}", g.p, g.m, g.cell, g.heap, g.val, g.state); }
        println!("{:?}", h);
    }
    {
        let g: Cow<F> = Cow::Owned(f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.value, g.val, g.v.len());
    }
    {
        let g = AssertUnwindSafe(f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.value, g.val, g.v.len());
    }
    {
        let g = Box::new(f());
        println!("{} {} {} {} {} {}", g.p, g.m, g.l, g.value, g.val, g.v.len());
    }
    {
        let x = Rc::new(RefCell::new(f()));
        println!("{} {}", x.borrow().p, x.borrow().val);
        x.borrow_mut().p = 3;
        println!("{}", x.borrow().p);
    }
    {
        let x = Arc::new(Mutex::new(f()));
        println!("{}", x.lock().unwrap().p);
        println!("{}", x.lock().unwrap().m);
        x.lock().unwrap().p = 3;
        x.lock().unwrap().m = 3;
        println!("{:?}", x.lock().unwrap());
    }
    {
        let x = Mutex::new(f());
        let g = x.lock().unwrap();
        let F { p, m, .. } = &*g;
        println!("{p} {m}");
    }
    {
        let x = Mutex::new(f());
        let g = x.lock().unwrap();
        let r = &g.p;
        let s = &g.m;
        println!("{r} {s}");
    }
    {
        let x = Mutex::new(f());
        let mut g = x.lock().unwrap();
        let r = &mut g.p;
        *r = 5;
        let s = &mut g.m;
        *s = 3;
        println!("{:?}", *g);
    }
    {
        let x = Mutex::new((f(), 1));
        let mut g = x.lock().unwrap();
        g.0.p = 3;
        g.1 = 4;
        println!("{} {}", g.0.p, g.1);
    }
    {
        let x = Mutex::new(vec![f()]);
        let mut g = x.lock().unwrap();
        g[0].p = 3;
        g[0].m = 4;
        println!("{} {}", g[0].p, g[0].m);
    }
    {
        let g = Rc::new(f());
        let h = move || g.p + g.m;
        println!("{}", h());
    }
    {
        let g = Rc::new(f());
        let h = || g.p + g.m;
        println!("{}", h());
    }
    {
        let x = Mutex::new(f());
        let h = || x.lock().unwrap().m + 1;
        println!("{}", h());
    }
    {
        let x = Mutex::new(f());
        let g = x.lock().unwrap();
        let h = || g.m + 1;
        println!("{}", h());
    }
    {
        let x = RwLock::new(f());
        let g = x.read().unwrap();
        println!("{} {}", g.v.len(), g.p.count_ones());
    }
}
