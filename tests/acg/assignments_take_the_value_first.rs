// `place = value` evaluates the value first, then what is on the way to the place; and so does `place op= value` of numbers.
// An overloaded `op=` is a call: its place comes first.
#![allow(dead_code, unused_variables, unused_assignments, unused_mut)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::{Add, AddAssign, Deref, DerefMut, Index, IndexMut};
use std::rc::Rc;
use std::sync::Mutex;

#[derive(Default, Debug)]
struct P {
    n: u32,
    v: Vec<u32>,
    b: Box<u32>,
}

fn p() -> P {
    P { n: 0, v: vec![1, 2], b: Box::new(1) }
}

fn t(s: &str) -> u32 {
    println!("{}", s);
    0
}

fn u(s: &str) -> usize {
    println!("{}", s);
    0
}

fn m<'a>(p: &'a mut P, s: &str) -> &'a mut P {
    println!("{}", s);
    p
}

/// Derefs to a P, and says which way
struct D(P);

impl Deref for D {
    type Target = P;
    fn deref(&self) -> &P {
        println!("deref");
        &self.0
    }
}

impl DerefMut for D {
    fn deref_mut(&mut self) -> &mut P {
        println!("deref_mut");
        &mut self.0
    }
}

struct I(Vec<u32>);

impl Index<usize> for I {
    type Output = u32;
    fn index(&self, i: usize) -> &u32 {
        println!("index");
        &self.0[i]
    }
}

impl IndexMut<usize> for I {
    fn index_mut(&mut self, i: usize) -> &mut u32 {
        println!("index_mut");
        &mut self.0[i]
    }
}

/// A guard: made, and dropped
struct G<'a>(&'a mut P, &'a str);

impl<'a> Drop for G<'a> {
    fn drop(&mut self) {
        println!("drop {}", self.1);
    }
}

impl<'a> Deref for G<'a> {
    type Target = P;
    fn deref(&self) -> &P {
        self.0
    }
}

impl<'a> DerefMut for G<'a> {
    fn deref_mut(&mut self) -> &mut P {
        self.0
    }
}

fn g<'a>(p: &'a mut P, s: &'a str) -> G<'a> {
    println!("make {}", s);
    G(p, s)
}

#[derive(Clone, Copy, Debug)]
struct W(u32);

impl Add for W {
    type Output = W;
    fn add(self, o: W) -> W {
        println!("add");
        W(self.0 + o.0)
    }
}

impl AddAssign for W {
    fn add_assign(&mut self, o: W) {
        println!("add_assign");
        self.0 += o.0
    }
}

fn wm<'a>(x: &'a mut W, s: &str) -> &'a mut W {
    println!("{}", s);
    x
}

fn w(s: &str) -> W {
    println!("{}", s);
    W(1)
}

fn um<'a>(x: &'a mut u32, s: &str) -> &'a mut u32 {
    println!("{}", s);
    x
}

fn ur<'a>(x: &'a u32, s: &str) -> &'a u32 {
    println!("{}", s);
    x
}

/// Says when it is dropped
struct N(&'static str);

impl N {
    fn n(&self) -> u32 {
        self.0.len() as u32
    }
}

impl Drop for N {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn mk(s: &'static str) -> N {
    println!("make {}", s);
    N(s)
}

struct H {
    n: N,
    o: Option<N>,
}

fn h(s: &'static str) -> H {
    H { n: N(s), o: None }
}

fn oh(x: &mut H, k: bool) -> Option<&mut H> {
    if k { Some(x) } else { None }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct C3(u64, u64, u64);

#[derive(Debug)]
struct X {
    b: Box<u32>,
    v: Vec<u32>,
    s: String,
    n: u32,
    c: C3,
}

fn x() -> X {
    X { b: Box::new(1), v: vec![1, 2], s: "s".to_string(), n: 1, c: C3(1, 2, 3) }
}

/// Changes what the right side reads
fn chg(x: &mut X) -> &mut X {
    x.c = C3(9, 9, 9);
    x.n = 9;
    x.s = "chg".to_string();
    x
}

fn len(c: &Mutex<Vec<u32>>) -> u32 {
    c.lock().unwrap().len() as u32
}

/// `+=` on a place of a type that a bound names is a call of `add_assign` in the generic fn (the place first), even
/// where the type is a number; not where the bound says which number it is
trait Sum {
    type N: AddAssign<u32>;
}

impl Sum for u8 {
    type N = u32;
}

fn of_assoc<T: Sum>(v: &mut [T::N]) {
    v[u("l")] += t("r");
}

fn of_assoc_field<T: Sum>(v: &mut Vec<(T::N, u32)>) {
    v[u("l")].0 += t("r");
    v[u("l")].1 += t("r");
}

fn of_item<I: Iterator>(v: &mut [I::Item], _: I)
where
    I::Item: AddAssign<u32>,
{
    v[u("l")] += t("r");
}

fn of_known_item<I: Iterator<Item = u32>>(v: &mut [I::Item], _: I) {
    v[u("l")] += t("r");
}

fn of_known_assoc<T>(v: &mut [T::N])
where
    T: Sum<N = u32>,
{
    v[u("l")] += t("r");
}

trait Known: Sum<N = u32> {}

impl Known for u8 {}

fn of_super<T: Known>(v: &mut [T::N]) {
    v[u("l")] += t("r");
}

fn of_projection<T: Sum<N = <u8 as Sum>::N>>(v: &mut [T::N]) {
    v[u("l")] += t("r");
}

fn of_projection_of<T: Sum<N = U::N>, U: Sum>(v: &mut [T::N]) {
    v[u("l")] += t("r");
}

fn of_collected<I: Iterator<Item = u32>>(i: I) {
    let mut v: Vec<_> = i.collect();
    v[u("l")] += t("r");
}

fn of_local<T>(x: T::N)
where
    T: Sum,
{
    let mut v = vec![x];
    v[u("l")] += t("r");
    let mut w = vec![1u32];
    w[u("l")] ^= t("r");
}

fn of_gotten<T: Sum>(m: &mut HashMap<u8, T::N>) {
    *m.get_mut(&(u("l") as u8)).unwrap() += t("r");
}

fn of_into<I: IntoIterator>(v: &mut I::Item)
where
    I::Item: AddAssign<u32>,
{
    *{
        u("l");
        v
    } += t("r");
}

struct Pair<T: Sum> {
    a: T::N,
    b: (u32, [T::N; 1]),
}

impl<T: Sum> Pair<T> {
    fn me(&mut self) -> &mut Self {
        u("l");
        self
    }

    fn a(&mut self) -> &mut T::N {
        u("l");
        &mut self.a
    }

    fn add(&mut self) {
        self.me().a += t("r");
        self.me().b.1[0] += t("r");
        *self.a() += t("r");
        self.b.1[u("l")] += t("r");
        println!("-");
        self.me().b.0 += t("r");
    }
}

struct Sums<T: Sum> {
    v: Vec<T::N>,
}

impl<T: Sum> Sums<T> {
    fn add(&mut self) {
        self.v[u("l")] += t("r");
    }
}

fn main() {
    println!("== calls on the way");
    {
        let mut x = p();
        m(&mut x, "l").n = t("r");
    }
    {
        let mut x = p();
        *m(&mut x, "l").b = t("r");
    }
    {
        let mut x = p();
        m(&mut x, "l").v[u("i")] = t("r");
    }
    {
        let mut x = p();
        x.v[u("i")] = t("r");
    }
    {
        let mut x = p();
        m(&mut x, "l").n += t("r");
    }
    {
        let mut x = p();
        m(&mut x, "l").v[u("i")] += t("r");
    }
    {
        let mut x = p();
        m(&mut x, "l").v[u("i")] = { let k = t("r"); k + 1 };
    }
    {
        let mut v = vec![1, 2];
        let i = &mut 0;
        v[{ *i += 1; *i }] = { println!("r"); 3 };
        println!("{:?}", v);
    }
    println!("== a Deref and an IndexMut");
    {
        let mut x = D(p());
        x.n = t("r");
    }
    {
        let mut x = D(p());
        x.n += t("r");
    }
    {
        let mut x = D(p());
        x.v[u("i")] = t("r");
    }
    {
        let mut x = I(vec![1, 2]);
        x[u("i")] = t("r");
    }
    {
        let mut x = I(vec![1, 2]);
        x[u("i")] += t("r");
    }
    println!("== guards");
    {
        let mut x = p();
        g(&mut x, "l").n = t("r");
        println!("end");
    }
    {
        let mut x = p();
        g(&mut x, "l").n += t("r");
        println!("end");
    }
    {
        let mut x = p();
        g(&mut x, "l").v = vec![t("r")];
        println!("end");
    }
    {
        let mut x = p();
        g(&mut x, "l").v[u("i")] = t("r");
        println!("end");
    }
    {
        let mut x = p();
        let mut y = p();
        g(&mut x, "l").n = g(&mut y, "r").n;
        println!("end");
    }
    {
        let mut x = p();
        let mut y = p();
        g(&mut x, "l").n += g(&mut y, "r").n;
        println!("end");
    }
    println!("== a cell read on the right");
    {
        let c = RefCell::new(p());
        c.borrow_mut().n = { let k = c.borrow().n; k + 1 };
        println!("{}", c.borrow().n);
    }
    {
        let c = RefCell::new(p());
        c.borrow_mut().v[0] = { let k = c.borrow().n; k + 1 };
        println!("{:?}", c.borrow());
    }
    {
        let c = RefCell::new(p());
        *c.borrow_mut() = { let n = c.borrow().n; P { n: n + 1, ..p() } };
        println!("{:?}", c.borrow());
    }
    {
        let c = RefCell::new(1);
        *c.borrow_mut() = { let n = *c.borrow(); n + 1 };
        println!("{:?}", c.borrow());
    }
    {
        let c = RefCell::new(vec![1u32, 2, 3]);
        let f = || { c.borrow_mut()[1] = { let n = c.borrow().len(); n as u32 }; };
        f();
        println!("{:?}", c.borrow());
    }
    {
        let c = Mutex::new(vec![1, 2]);
        *c.lock().unwrap() = vec![len(&c); 2];
        c.lock().unwrap()[0] = len(&c) + 1;
        println!("{:?}", c.lock().unwrap());
    }
    println!("== operators");
    {
        let mut a = 1u32;
        let b = 2u32;
        *um(&mut a, "l") += *ur(&b, "r");
        println!("{a}");
    }
    {
        let mut a = 1u32;
        let b = 2u32;
        *um(&mut a, "l") += ur(&b, "r");
        println!("{a}");
    }
    {
        let mut a = 1u32;
        let b = 2u32;
        *um(&mut a, "l") = *ur(&b, "r");
        println!("{a}");
    }
    {
        let mut a = W(1);
        *wm(&mut a, "l") += w("r");
        println!("{a:?}");
    }
    {
        let mut a = W(1);
        *wm(&mut a, "l") = w("r");
        println!("{a:?}");
    }
    {
        let mut a = W(1);
        *wm(&mut a, "l") = w("r") + w("s");
        println!("{a:?}");
    }
    {
        let mut a = [W(1), W(2)];
        a[{ t("i"); 1 }] += w("r");
        println!("{a:?}");
    }
    {
        let mut a = [W(1), W(2)];
        a[{ t("i"); 1 }] = w("r");
        println!("{a:?}");
    }
    println!("== the right side changes the place");
    {
        let mut v = vec![1u32];
        v[0] = { for i in 0..100 { v.push(i); } 7 };
        println!("{} {}", v[0], v.len());
    }
    {
        let mut v = vec![1u32];
        v[0] = { v = vec![5, 6]; 7 };
        println!("{:?}", v);
    }
    {
        let mut v = vec![String::new()];
        v[0] = { v = vec!["a".into(), "b".into()]; "c".into() };
        println!("{:?}", v);
    }
    {
        let mut x = x();
        *x.b = { x.b = Box::new(5); 7 };
        println!("{:?}", x);
    }
    {
        let mut x = x();
        x.v[1] = { x.v = vec![5, 6]; x.v[0] + 1 };
        println!("{:?}", x);
    }
    {
        let (mut a, mut b) = (1, 2);
        let mut p = &mut a;
        *p = { p = &mut b; 7 };
        println!("{a} {b}");
    }
    {
        let mut i = 0;
        let mut v = vec![1u32, 2];
        v[i] = { i += 1; 7 };
        println!("{:?}", v);
    }
    {
        let mut i = 0;
        let mut v = [1u32, 2];
        v[i] = { i += 1; 7 };
        println!("{:?}", v);
    }
    {
        let mut i = 0;
        let mut v = [1u32, 2];
        v[i] += { i += 1; 7 };
        println!("{:?}", v);
    }
    {
        let mut i = 0;
        let mut v = vec![1u32, 2];
        v[i] += { i += 1; 7 };
        println!("{:?}", v);
    }
    {
        let mut n = 1;
        n += { n = 5; 1 };
        println!("{n}");
    }
    {
        let mut n = 1;
        n -= { n = 5; 1 };
        println!("{n}");
        n *= { n += 1; n };
        println!("{n}");
        n <<= { n = 1; 2 };
        println!("{n}");
    }
    {
        let mut x = x();
        x.n += { x.n = 5; 1 };
        println!("{:?}", x);
    }
    {
        let mut x = x();
        x.v[0] += { x.v[0] = 5; 1 };
        println!("{:?}", x);
    }
    {
        let mut x = x();
        x.v[0] += { x.v = vec![7]; 1 };
        println!("{:?}", x);
    }
    {
        let mut x = x();
        *x.b += { x.b = Box::new(7); 1 };
        println!("{:?}", x);
    }
    {
        let mut n = 1;
        let r = &mut n;
        *r += { *r = 5; 1 };
        println!("{n}");
    }
    {
        let c = Cell::new(1);
        let mut v = vec![1, 2];
        v[c.get()] = { c.set(0); 7 };
        println!("{:?}", v);
    }
    println!("== the place changes the right side");
    {
        let mut x = x();
        let mut y = self::x();
        chg(&mut y).c = y.c;
        println!("{:?}", y);
    }
    {
        let mut y = x();
        chg(&mut y).n = y.n;
        println!("{:?}", y);
    }
    {
        let mut y = x();
        chg(&mut y).n += y.n;
        println!("{:?}", y);
    }
    {
        let mut y = x();
        chg(&mut y).c.0 += y.c.1;
        println!("{:?}", y);
    }
    {
        let mut z = self::x();
        let mut y = x();
        chg(&mut y).s = z.s;
        println!("{:?}", y);
    }
    println!("== no place in the end");
    {
        let mut a = h("a");
        a.n = mk("b");
        println!("end");
    }
    {
        let mut a = h("a");
        (|| { oh(&mut a, false)?.n = mk("b"); Some(1) })();
        println!("end");
    }
    {
        let mut a = h("a");
        (|| { oh(&mut a, true)?.n = mk("b"); Some(1) })();
        println!("end");
    }
    {
        let mut a = h("a");
        (|| { oh(&mut a, true)?.o = Some(mk("b")); Some(1) })();
        println!("end");
    }
    {
        let mut a = vec![h("a")];
        for i in 0..2 { a[if i == 1 { break } else { 0 }].n = mk("b"); }
        println!("end");
    }
    {
        let mut a = vec![h("a")];
        a.last_mut().unwrap().n = { let k = mk("k"); mk("b") };
        println!("end");
    }
    println!("== indexes");
    {
        let mut a = vec![0u32; 3];
        for i in 0..3 { a[i] = if i == 0 { 1 } else { a[i - 1] * 2 }; }
        println!("{a:?}");
    }
    {
        let mut a = vec![0u32; 3];
        for i in 0..3 { a[i] = match i { 0 => 5, 1 => continue, _ => break }; }
        println!("{a:?}");
    }
    {
        let mut a = [String::new(), String::new(), String::new()];
        let mut i = 0;
        while i < 2 { a[i] = { let s = format!("n{i}"); i += 1; s }; }
        println!("{a:?}");
    }
    {
        let mut a = [1u32, 2, 3];
        let mut p = 0;
        a[p] = { p = 2; a[p] };
        println!("{a:?}");
    }
    {
        let mut a = [1u32, 2, 3];
        let mut p = 0;
        a[p] = { p = 2; a[p] } + { p = 1; a[p] };
        println!("{a:?}");
    }
    {
        let mut a = [(1u32, "a".to_string()), (2, "b".into())];
        let mut p = 0;
        a[p].1 = { p = 1; std::mem::take(&mut a[0].1) };
        println!("{a:?}");
    }
    {
        let mut a = [(1u32, "a".to_string()), (2, "b".into())];
        let mut p = 0;
        a[p] = { p = 1; (9, std::mem::take(&mut a[0].1)) };
        println!("{a:?}");
    }
    {
        let mut b = Box::new((String::from("a"), 1));
        b.0 = { b = Box::new(("n".to_string(), 7)); "c".to_string() };
        println!("{b:?}");
    }
    {
        let mut b = Box::new((1u32, 1));
        b.0 += { b = Box::new((5, 7)); 1 };
        println!("{b:?}");
    }
    {
        let mut b = (Box::new((1u32, 1)), 2);
        b.0.0 = { b = (Box::new((5, 7)), 3); 9 };
        println!("{b:?}");
    }
    println!("== destructuring");
    {
        let mut x = p();
        (*m(&mut x, "l"), _) = (P { n: t("r"), ..p() }, 1);
    }
    {
        let mut x = p();
        let mut y = 0;
        (m(&mut x, "l").n, y) = (t("r"), 1);
    }
    {
        let mut x = p();
        let mut y = p();
        (m(&mut x, "l").n, m(&mut y, "l2").n) = (t("r"), t("r2"));
    }
    println!("== a struct literal with a base");
    {
        let q = P { n: mk("a").n() + 1, ..{ t("m"); p() } };
        t("end");
    }
    {
        let q = P { n: mk("a").n(), ..p() };
        t("end");
    }
    {
        let mut q = p();
        q = P { n: mk("a").n() + 1, ..{ t("m"); p() } };
        t("end");
    }
    {
        let q = P { n: mk("a").n() + 1, v: { t("m"); vec![1] }, b: Box::new(1) };
        t("end");
    }
    {
        let q = P { v: mk("ab").0.bytes().map(|b| b as u32).collect(), ..P { n: mk("c").n(), ..{ t("m"); p() } } };
        println!("{:?}", q);
    }
    println!("== a type that a bound names");
    {
        let mut v = [1, 2];
        of_assoc::<u8>(&mut v);
        of_item(&mut v, 0..3);
        println!("{v:?}");
        of_known_item(&mut v, 0..3);
        of_known_assoc::<u8>(&mut v);
        println!("{v:?}");
        let mut v = vec![(1, 1)];
        of_assoc_field::<u8>(&mut v);
        println!("{v:?}");
        let mut s = Sums::<u8> { v: vec![1] };
        s.add();
        println!("{:?}", s.v);
    }
    {
        let mut v = [1];
        of_super::<u8>(&mut v);
        of_projection::<u8>(&mut v);
        println!("-");
        of_projection_of::<u8, u8>(&mut v);
        println!("-");
        of_collected(0..1);
        println!("-");
        of_local::<u8>(1);
        println!("-");
        of_gotten::<u8>(&mut HashMap::from([(0, 1)]));
        of_into::<Vec<u32>>(&mut v[0]);
        println!("-");
        Pair::<u8> { a: 1, b: (1, [1]) }.add();
    }
}
