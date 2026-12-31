// The literals and the closures that a bound of one of std's traits types: rustc takes `fn f<T: Into<Vec<u8>>>(t: T)`
// given `[1, 2]` as an array of u8, and `struct Step<F: Fn(u8) -> u8>(F)` given `|x| ..` as a closure of a u8.
use std::borrow::{Borrow, Cow};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::iter::FromIterator;
use std::mem::size_of_val;
use std::ops::{Add, Deref, Index, Mul};
use std::rc::Rc;

struct Step<F: Fn(u8) -> u8>(F);
struct Named<F: Fn(u8) -> u8> { f: F, n: u32 }
enum Which<F: Fn(&str) -> usize> { Text(F), Nothing }
struct Wait<F>(F) where F: FnMut(u8, u16) -> u32;

fn closures() {
    let step = Step(|x| x.wrapping_add(255));
    println!("{}", (step.0)(1));
    let named = Named { n: 7, f: |x| x << 7 };
    println!("{} {}", (named.f)(3), named.n);
    let which = Which::Text(|s| s.trim().len());
    if let Which::Text(f) = &which { println!("{}", f(" ab ")) }
    let _: Which<fn(&str) -> usize> = Which::Nothing;
    let mut seen = 0u32;
    let mut wait = Wait(|a, b| { seen += u32::from(a) + u32::from(b); seen });
    (wait.0)(1, 2);
    println!("{}", (wait.0)(3, 4));
}

fn total<I: IntoIterator<Item = u8>>(items: I) -> usize { items.into_iter().map(|x| size_of_val(&x)).sum() }
fn total_ref<'a, I: IntoIterator<Item = &'a u16>>(items: I) -> usize { items.into_iter().map(|x| size_of_val(x)).sum() }
fn pairs<I: IntoIterator<Item = (u8, u16)>>(items: I) -> String { items.into_iter().map(|(a, b)| format!("{}{}", size_of_val(&a), size_of_val(&b))).collect() }

fn items() {
    println!("{} {} {} {}", total(Some(1)), total([1, 2]), total(vec![1, 2, 3]), total(None));
    println!("{} {}", total_ref(&[1, 2]), total_ref(&vec![1]));
    println!("{} {}", pairs([(1, 2)]), pairs(HashMap::from([(1, 2)])));
}

fn into_bytes<T: Into<Vec<u8>>>(t: T) -> usize { t.into().iter().map(|x| size_of_val(x)).sum() }
fn into_pair<T: Into<[u8; 2]>>(t: T) -> usize { size_of_val(&t.into()) }
fn into_slice<T: Into<Box<[u16]>>>(t: T) -> usize { size_of_val(&*t.into()) }
fn into_cow<'a, T: Into<Cow<'a, [u8]>>>(t: T) -> usize { size_of_val(&*t.into()) }
fn into_map<T: Into<BTreeMap<u8, u16>>>(t: T) -> usize { t.into().iter().map(|(k, v)| size_of_val(k) + size_of_val(v)).sum() }
fn made_of<T: From<u8>>(_: T) -> usize { std::mem::size_of::<T>() }
fn convert<T: Into<U>, U>(t: T) -> U { t.into() }

fn conversions() {
    println!("{} {} {}", into_bytes([1, 2]), into_bytes(&[1, 2, 3]), into_bytes(VecDeque::from([1])));
    println!("{} {} {}", into_pair([1, 2]), into_slice([1, 2]), into_slice(vec![1]));
    println!("{} {} {}", into_cow(vec![1, 2]), into_cow(&[1, 2, 3]), into_cow(&[1][..]));
    println!("{} {}", into_map([(1, 2)]), made_of(Some(1)));
    let list: Vec<u16> = convert([1, 2]);
    let some: Option<u8> = convert(3);
    let cell: RefCell<u8> = convert(4);
    println!("{} {} {}", size_of_val(&list[0]), size_of_val(&some), size_of_val(&cell));
}

fn same<A: PartialEq<B>, B>(a: A, b: B) -> String { format!("{} {} {}", a == b, size_of_val(&a), size_of_val(&b)) }
fn sum<A: Add<B, Output = A>, B>(a: A, b: B) -> usize { size_of_val(&(a + b)) }
fn scale<T: Mul<f32, Output = f32>>(t: T) -> f32 { t * 2.0 }
fn first<T: Index<usize, Output = u8>>(t: T) -> usize { size_of_val(&t[0]) }
fn target<T: Deref<Target = u16>>(t: T) -> usize { size_of_val(&*t) }
fn lent<T: Borrow<u8>>(t: T) -> usize { let x: &u8 = t.borrow(); size_of_val(x) }

fn operators() {
    println!("{} / {} / {}", same(1, 1u8), same(Some(1), Some(1u16)), same((1, 2), (1u8, 3u16)));
    println!("{} / {}", same(None, Some(1u8)), same([1, 2], [1u8, 2]));
    println!("{} {} {}", sum(1, 2u8), scale(1.5), scale(&1.5));
    println!("{} {} {}", first([1, 2]), first(vec![1]), first(VecDeque::from([1])));
    println!("{} {} {}", target(Rc::new(1)), lent(1), lent(Box::new(1)));
}

fn grow<C: Extend<u16>>(mut c: C) -> C { c.extend([5, 6]); c }
fn build<C: FromIterator<u8>>() -> C { Some(1u8).into_iter().chain(Some(2)).collect() }

fn collections() {
    let list = grow(vec![1, 2]);
    let set = grow(BTreeSet::new());
    println!("{:?} {} {:?} {}", list, size_of_val(&list[0]), set, set.iter().map(|x| size_of_val(x)).sum::<usize>());
    let list: Vec<_> = build();
    let set: HashSet<_> = build();
    println!("{:?} {} {}", list, size_of_val(&list[0]), set.iter().map(|x| size_of_val(x)).sum::<usize>());
    let cell = Cell::new(3);
    println!("{}", size_of_val(&cell));
}

fn main() {
    closures();
    items();
    conversions();
    operators();
    collections();
}
