// A place that a method, an operator or a macro borrows mutably through a program's `DerefMut` is reached by `deref_mut`;
// what is only read, an index and the arguments too, by `deref`.
#![allow(dead_code, unused_variables, unused_assignments, unused_mut, unused_must_use)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::ops::{AddAssign, BitXorAssign, Deref, DerefMut, Index, IndexMut, MulAssign, RangeFrom};
use std::rc::Rc;
use std::sync::Mutex;

trait Twice {
    fn twice(&self) -> u8;
}

impl Twice for [u8; 2] {
    fn twice(&self) -> u8 {
        self[0] * 2
    }
}

trait TwiceMut {
    fn twice(&mut self) -> u8;
    fn double(&mut self);
}

impl TwiceMut for [u8] {
    fn twice(&mut self) -> u8 {
        100
    }
    fn double(&mut self) {
        for x in self {
            *x *= 2;
        }
    }
}

/// Derefs to a text, and has ranges of its own, of its numbers
struct Named {
    name: String,
    numbers: Vec<u8>,
}

impl Deref for Named {
    type Target = str;
    fn deref(&self) -> &str {
        &self.name
    }
}

impl Index<RangeFrom<usize>> for Named {
    type Output = [u8];
    fn index(&self, r: RangeFrom<usize>) -> &[u8] {
        println!("index");
        &self.numbers[r]
    }
}

impl IndexMut<RangeFrom<usize>> for Named {
    fn index_mut(&mut self, r: RangeFrom<usize>) -> &mut [u8] {
        println!("index_mut");
        &mut self.numbers[r]
    }
}

struct Hook<F> {
    hook: F,
}

trait Callback: Fn(u8) -> u8 {}

impl<F: Fn(u8) -> u8> Callback for F {}

fn both<F: FnMut(u8) -> u8 + Fn(u8) -> u8>(x: &B<Hook<F>>) -> u8 {
    (x.hook)(1)
}

fn both_where<F>(x: &B<Hook<F>>) -> u8
where
    F: FnMut(u8) -> u8,
    F: Fn(u8) -> u8,
{
    (x.hook)(2)
}

fn by_supertrait<F: Callback + FnMut(u8) -> u8>(x: &B<Hook<F>>) -> u8 {
    (x.hook)(3)
}

fn by_mut<F: FnMut(u8) -> u8>(x: &mut B<Hook<F>>) -> u8 {
    (x.hook)(4)
}

// (that nothing calls)
fn both_unused<F: FnMut(u8) -> u8 + Fn(u8) -> u8>(x: &B<Hook<F>>, f: F, g: &F) -> u8 {
    (x.hook)(1) + f(1) + g(1)
}

/// Derefs to a T, and says which way
struct B<T> {
    zz: T,
}

fn b<T>(zz: T) -> B<T> {
    B { zz: zz }
}

impl<T> Deref for B<T> {
    type Target = T;
    fn deref(&self) -> &T {
        println!("deref");
        &self.zz
    }
}

impl<T> DerefMut for B<T> {
    fn deref_mut(&mut self) -> &mut T {
        println!("deref_mut");
        &mut self.zz
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
struct W(u32);

impl W {
    fn inc(&mut self) {
        self.0 += 1
    }
    fn get(&self) -> u32 {
        self.0
    }
}

impl AddAssign for W {
    fn add_assign(&mut self, o: W) {
        println!("add_assign");
        self.0 += o.0
    }
}

trait Bump {
    fn bump(&mut self);
    fn see(&self) -> usize;
}

impl Bump for W {
    fn bump(&mut self) {
        self.0 += 10
    }
    fn see(&self) -> usize {
        self.0 as usize
    }
}

impl Bump for [u32] {
    fn bump(&mut self) {
        for x in self {
            *x += 10
        }
    }
    fn see(&self) -> usize {
        self.len()
    }
}

struct Inner {
    c: Vec<u32>,
    s: String,
    a: [u32; 3],
    w: W,
    o: Option<u32>,
    m: HashMap<u8, u8>,
    b: Box<W>,
    bs: Box<String>,
    n: usize,
    r: RefCell<Vec<u32>>,
    f: Box<dyn FnMut(u32) -> u32>,
}

fn d() -> B<Inner> {
    let mut sum = 0;
    let mut m = HashMap::new();
    m.insert(1, 1);
    b(Inner {
        c: vec![3, 1, 2],
        s: "s".to_string(),
        a: [3, 1, 2],
        w: W(1),
        o: Some(1),
        m: m,
        b: Box::new(W(1)),
        bs: Box::new("b".to_string()),
        n: 1,
        r: RefCell::new(vec![1]),
        f: Box::new(move |x| {
            sum += x;
            sum
        }),
    })
}

/// `&self` methods with the names of a slice's `&mut self` ones, as an atomic pointer's `swap`
struct Shared(Cell<u32>);

impl Shared {
    fn swap(&self, to: u32) -> u32 {
        self.0.replace(to)
    }
    fn sort(&self) -> u32 {
        self.0.get()
    }
    fn get_mut(&self) -> &Cell<u32> {
        &self.0
    }
}

struct Held {
    s: B<Shared>,
    b: Box<Shared>,
    v: Vec<Shared>,
}

fn held() -> Held {
    Held { s: b(Shared(Cell::new(1))), b: Box::new(Shared(Cell::new(2))), v: vec![Shared(Cell::new(3))] }
}

fn call<F: FnMut(u32) -> u32>(x: &mut B<(F, u32)>) -> u32 {
    (x.0)(1)
}

fn add<T: AddAssign + Copy>(x: &mut B<Vec<T>>, by: T) {
    x[0] += by;
    x[0].add_assign(by);
}

fn main() {
    println!("== fields");
    {
        let mut x = d();
        x.s.push('z');
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.c.sort();
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.c.iter_mut().for_each(|x| *x += 1);
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.a.iter_mut().for_each(|x| *x += 1);
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.a.sort();
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.w += W(1);
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.w.inc();
        println!("{:?} {:?} {} {:?}", x.zz.c, x.zz.a, x.zz.s, x.zz.w);
    }
    {
        let mut x = d();
        x.w.get();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.o.take();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        if let Some(v) = &mut x.o { *v += 1; }
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.m.insert(1, 1);
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        *x.m.entry(1).or_default() += 1;
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.b.inc();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.b.get();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        *x.b += W(1);
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        *x.bs += "a";
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.bs.len();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        for v in &mut x.c { *v += 1; }
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.c[0] += 1;
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.c[0].add_assign(1);
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.c[1..].sort();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    {
        let mut x = d();
        x.s.make_ascii_uppercase();
        println!("{:?} {:?} {:?} {:?} {}", x.zz.c, x.zz.o, x.zz.m, x.zz.b, x.zz.bs);
    }
    println!("== methods of what a field derefs to");
    {
        let mut x = d();
        x.w.add_assign(W(1));
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        (x.w).add_assign(W(1));
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        (&mut x.w).add_assign(W(1));
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        (*x.b).inc();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        (&mut x.b).inc();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.a.reverse();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.a.swap(0, 1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.a[..].fill(1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.c.fill(1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.c.as_mut_slice().fill(1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        for v in x.c.iter_mut().rev() { *v += 1; }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        for v in x.a.iter_mut() { *v += 1; }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        for v in &mut x.a { *v += 1; }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        for v in x.m.values_mut() { *v += 1; }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        for v in x.c.drain(..) { }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.c.chunks_mut(2).for_each(|c| c[0] = 1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        x.c.split_at_mut(1).0[0] = 1;
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    {
        let mut x = d();
        *x.c.iter_mut().next().unwrap() = 1;
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.m, x.zz.b);
    }
    println!("== patterns, closures and references");
    {
        let mut x = d();
        match &mut x.o { Some(v) => *v += 1, None => {} }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        match x.o { Some(ref mut v) => *v += 1, None => {} }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        if let Some(ref mut v) = x.o { *v += 1; }
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        while let Some(v) = x.c.pop() {}
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let mut f = || x.w.inc();
        f();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let mut f = || x.w += W(1);
        f();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let mut f = || x.a[1] = 1;
        f();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let y = &mut x;
        y.w += W(1);
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let y = &mut x;
        y.b.0 += 1;
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        let y = &mut x;
        y.b.inc();
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    {
        let mut x = d();
        x.o = None;
        println!("{:?} {:?} {:?} {:?}", x.zz.c, x.zz.a, x.zz.o, x.zz.b);
    }
    println!("== write!");
    {
        let mut x = d();
        { use std::fmt::Write; write!(x.s, "{}", 1).unwrap(); }
        println!("{}", x.zz.s);
    }
    {
        let mut x = b(vec![String::new()]);
        { use std::fmt::Write; write!(x[0], "a").unwrap(); x[0].write_str("b").unwrap(); }
        println!("{:?}", x.zz);
    }
    {
        let mut x = b(Vec::<u8>::new());
        { use std::io::Write; write!(x, "a").unwrap(); x.write_all(b"b").unwrap(); }
        println!("{:?}", x.zz);
    }
    println!("== indexes");
    {
        let mut x = b(vec![b(W(1))]);
        x[0].inc();
    }
    {
        let mut x = b(vec![b(W(1))]);
        x[0].get();
    }
    {
        let mut x = b(vec![b(W(1))]);
        *x[0] = W(1);
    }
    {
        let mut x = b(vec![b(W(1))]);
        *x[0] += W(1);
    }
    {
        let mut x = b(vec![W(1)]);
        x[0].0 = 2;
    }
    {
        let mut x = b(vec![W(1)]);
        x[0].0 += 2;
    }
    {
        let mut x = b(vec![W(1)]);
        let r = &mut x[0];
        r.inc();
    }
    {
        let mut x = b(vec![W(1)]);
        let ref mut r = x[0];
        r.inc();
    }
    {
        let mut x = b(vec![W(1)]);
        let W(ref mut r) = x[0];
        *r = 1;
    }
    {
        let mut x = b(vec![W(1)]);
        match &mut x[0] { W(r) => *r = 1 }
    }
    {
        let mut x = b(vec![Some(1u32)]);
        if let Some(ref mut r) = x[0] { *r = 1 }
    }
    {
        let mut x = b(vec![Some(1u32)]);
        x[0].take();
    }
    {
        let mut x = b(vec![Some(1u32)]);
        x[0].as_mut().map(|x| *x = 1);
    }
    {
        let mut x = b(vec![Some(1u32)]);
        x[0].is_some();
    }
    {
        let mut x = b(vec![String::new()]);
        x[0].push('a');
    }
    {
        let mut x = b(vec![String::new()]);
        x[0] += "a";
    }
    {
        let mut x = b(vec![String::new()]);
        x[0].len();
    }
    {
        let mut x = b(vec![1u8.wrapping_add(1), 2]);
        x[0].add_assign(1);
    }
    {
        let mut x = b(vec![1u8, 2]);
        x.swap(0, 1);
    }
    {
        let mut x = b([3u8, 2]);
        x[..].sort();
    }
    {
        let mut x = d();
        let y = d();
        x.a[y.n] = 1;
        x.c[y.n] += 1;
        x.a[y.n..].bump();
        println!("{:?} {:?}", x.zz.a, x.zz.c);
    }
    {
        let mut x = b(vec![vec![1u32, 2]]);
        x[0][1] = 5;
        x[0].push(3);
        x[0][1..].reverse();
        for v in &mut x[0] { *v += 1; }
        println!("{:?} {}", x.zz, x[0].len());
    }
    {
        let mut x = b(VecDeque::new());
        x.push_back(1u8);
        x[0] = 2;
        x[0] += 1;
        println!("{:?} {}", x.zz, x[0]);
    }
    println!("== several");
    {
        let mut x = b(b(W(1)));
        x.inc();
    }
    {
        let mut x = b(b(W(1)));
        x.bump();
    }
    {
        let mut x = b(b(W(1)));
        **x = W(3);
    }
    {
        let mut x = b(b((W(1), 2u32)));
        x.1 = 3;
    }
    {
        let mut x = b(b((W(1), 2u32)));
        (**x).0 += W(3);
    }
    {
        let mut x = b(b((W(1), 2u32)));
        (**x).0.inc();
    }
    {
        let mut x = b(Box::new(W(1)));
        x.inc();
    }
    {
        let mut x = b(Box::new(W(1)));
        x.get();
    }
    {
        let mut x = b(Box::new(W(1)));
        **x = W(2);
    }
    {
        let mut x = b(Box::new(W(1)));
        **x += W(2);
    }
    {
        let mut x = Box::new(b(W(1)));
        x.inc();
    }
    {
        let mut x = Box::new(b(W(1)));
        **x += W(1);
    }
    {
        let mut x = Box::new(b((W(1), 1u32)));
        x.1 += 1;
    }
    {
        let mut x = Box::new(b((W(1), 1u32)));
        x.0.inc();
    }
    {
        let mut z = b((W(1), 1u32));
        let x = &mut z;
        let x = &mut *x;
        (x.0).inc();
    }
    {
        let mut z = b(vec![W(1)]);
        let mut f = || z[0].inc();
        f();
    }
    {
        let z = RefCell::new(b(vec![W(1)]));
        z.borrow_mut()[0].inc();
    }
    {
        let z = Mutex::new(b((W(1), 1u32)));
        z.lock().unwrap().1 += 1;
    }
    println!("== slices of a trait");
    {
        let mut x = d();
        x.a.bump();
        x.a[1..].bump();
        println!("{:?} {}", x.zz.a, x.a.see());
    }
    println!("== numbers");
    {
        let mut x = b(1u32);
        x.add_assign(2);
        *x += 1;
        println!("{}", x.zz);
    }
    {
        let mut x = b((1u32, 2.0f64, true));
        x.0.add_assign(2);
        x.1.mul_assign(3.0);
        x.2.bitxor_assign(true);
        println!("{:?}", x.zz);
    }
    {
        let mut x = b(Box::new(1u32));
        x.add_assign(2);
        println!("{}", x.zz);
    }
    {
        let mut x = b(vec![1u32]);
        x[0].add_assign(2);
        add(&mut x, 3);
        println!("{:?}", x.zz);
    }
    {
        let mut x = b(vec![W(1)]);
        add(&mut x, W(2));
        println!("{:?}", x.zz);
    }
    println!("== callees");
    {
        let mut x = d();
        println!("{} {}", (x.f)(1), (x.f)(2));
    }
    {
        let mut n = 0;
        let mut x = b((|a: u32| { n += a; n }, 1));
        println!("{} {}", call(&mut x), (x.0)(3));
    }
    {
        let mut x = b((|a: u32| a + 1, 1));
        println!("{} {}", call(&mut x), (x.0)(3));
    }
    println!("== text");
    {
        let mut x = b("abc".to_string());
        x.make_ascii_uppercase();
        x[1..].make_ascii_lowercase();
        println!("{} {}", x.zz, x[1..].len());
    }
    {
        let mut x = b(Box::new("abc".to_string()));
        x.make_ascii_uppercase();
        x[1..].make_ascii_lowercase();
        println!("{} {}", x.zz, x[1..].len());
    }
    {
        let mut x = Box::new("abc".to_string());
        x.make_ascii_uppercase();
        x[1..].make_ascii_lowercase();
        println!("{}", x);
    }
    {
        let mut x = ManuallyDrop::new("abc".to_string());
        x.make_ascii_uppercase();
        x[1..].make_ascii_lowercase();
        println!("{}", *x);
    }
    {
        let x = Mutex::new("abc".to_string());
        x.lock().unwrap().make_ascii_uppercase();
        x.lock().unwrap()[1..].make_ascii_lowercase();
        println!("{}", x.lock().unwrap());
    }
    {
        let mut m = BTreeMap::new();
        m.insert(1, "abc".to_string());
        m.get_mut(&1).unwrap()[1..].make_ascii_uppercase();
        println!("{:?}", m);
    }
    {
        let x: Rc<Box<str>> = Rc::new("abc".into());
        println!("{:?} {}", x[1..].find('c'), x[1..].to_owned());
    }
    println!("== a clone");
    {
        let mut x = b("abc".to_string());
        let r = &mut x;
        let s = r.clone() + "d";
        println!("{}", s);
    }
    {
        let mut x = b(vec!["abc".to_string()]);
        let r = &mut x;
        r[0] = r[0].clone() + "d";
        println!("{:?}", x.zz);
    }
    println!("== `&self` methods with the names of a slice's");
    {
        let x = Rc::new(b(held()));
        println!("{} {} {}", x.s.swap(5), x.s.sort(), x.s.get_mut().get());
        println!("{} {} {}", x.b.swap(5), x.b.sort(), x.b.get_mut().get());
        println!("{} {} {}", x.v[0].swap(5), x.v[0].sort(), x.v[0].get_mut().get());
    }
    {
        let mut x = b(held());
        println!("{} {} {}", x.s.swap(5), x.s.sort(), x.s.get_mut().get());
        x.v.swap(0, 0);
        println!("{} {}", x.b.swap(5), x.v[0].swap(5));
    }
    {
        let x = RefCell::new(b(held()));
        println!("{}", x.borrow().s.swap(5));
        println!("{}", x.borrow_mut().s.swap(6));
    }
    println!("== an array's own method before its slice's");
    {
        let x = b(([3u8, 4], 1));
        println!("{}", x.0.twice());
    }
    {
        let mut x = b(([3u8, 4], 1));
        println!("{}", x.0.twice());
        x.0.double();
        println!("{:?}", x.zz);
    }
    println!("== ranges of a type's own that derefs to a text");
    {
        let mut x = Named { name: "abc".to_string(), numbers: vec![1, 2, 3] };
        x[1..].double();
        x[1..].reverse();
        println!("{:?} {} {}", x.numbers, x[1..].len(), x.len());
        let r = &mut x;
        r[2..].double();
        println!("{:?}", x.numbers);
    }
    println!("== an `FnMut` that is an `Fn` too");
    {
        let x = b(Hook { hook: |n: u8| n + 1 });
        println!("{} {} {}", both(&x), both_where(&x), by_supertrait(&x));
        let mut n = 0;
        let mut x = b(Hook { hook: |k: u8| { n += k; n } });
        println!("{} {}", by_mut(&mut x), by_mut(&mut x));
    }
    println!("== an index through nine pointers");
    {
        let x = Rc::new(Rc::new(Rc::new(Rc::new(Rc::new(Rc::new(Rc::new(Rc::new(Rc::new(vec![1])))))))));
        let n: u8 = x[0];
        println!("{} {}", n, std::mem::size_of_val(&x[0]));
    }
}
