// An untyped integer literal inside a generic struct's argument, passed to a fn whose bound the struct meets by
// one of several impls of the trait (one for each tuple length): the literal takes the impl's integer type, which
// the bound's associated type then reads (proptest's prop_oneof! weights in a TupleUnion of `(u32, Arc<S>)`)
use std::fmt;
use std::ops::{Range, RangeFrom};
use std::sync::Arc;

trait Strategy: fmt::Debug {
    type Value: fmt::Debug;
    fn pick(&self, seed: u32) -> Self::Value;
}

impl Strategy for Range<u8> {
    type Value = u8;
    fn pick(&self, seed: u32) -> u8 {
        self.start + (seed % (self.end - self.start) as u32) as u8
    }
}

impl Strategy for RangeFrom<u8> {
    type Value = u8;
    fn pick(&self, seed: u32) -> u8 {
        self.start.wrapping_add(seed as u8)
    }
}

type Weighted<T> = (u32, Arc<T>);

#[derive(Debug)]
struct Union<T>(T);

impl<T> Union<T> {
    fn new(options: T) -> Self {
        Union(options)
    }
}

impl<A: Strategy, B: Strategy<Value = A::Value>> Strategy for Union<(Weighted<A>, Weighted<B>)> {
    type Value = A::Value;
    fn pick(&self, seed: u32) -> A::Value {
        let ((wa, a), (wb, b)) = &self.0;
        if seed % (wa + wb) < *wa { a.pick(seed) } else { b.pick(seed) }
    }
}

impl<A: Strategy, B: Strategy<Value = A::Value>, C: Strategy<Value = A::Value>> Strategy
    for Union<(Weighted<A>, Weighted<B>, Weighted<C>)>
{
    type Value = A::Value;
    fn pick(&self, seed: u32) -> A::Value {
        let ((wa, a), (wb, b), (wc, c)) = &self.0;
        let at = seed % (wa + wb + wc);
        if at < *wa {
            a.pick(seed)
        } else if at < wa + wb {
            b.pick(seed)
        } else {
            c.pick(seed)
        }
    }
}

#[derive(Debug)]
struct Map<S, F> {
    source: S,
    fun: F,
}

impl<S: Strategy, O: fmt::Debug> Strategy for Map<S, fn(S::Value) -> O> {
    type Value = O;
    fn pick(&self, seed: u32) -> O {
        (self.fun)(self.source.pick(seed))
    }
}

fn static_map<S: Strategy, O: fmt::Debug>(source: S, fun: fn(S::Value) -> O) -> Map<S, fn(S::Value) -> O> {
    Map { source, fun }
}

fn weight_of<S: Strategy>(s: &S, seed: u32) -> S::Value {
    s.pick(seed)
}

#[derive(Debug)]
enum Bytes {
    One([u8; 1]),
}

fn one(a: u8) -> Bytes {
    Bytes::One([a])
}

fn main() {
    let two = Union::new(((1, Arc::new(0x80u8..0xC0u8)), (2, Arc::new(0xF5u8..))));
    let mapped = static_map(two, one);
    println!("{:?} {:?}", mapped.pick(4), mapped.pick(5));
    let three = Union::new(((1, Arc::new(10u8..20)), (1, Arc::new(30u8..40)), (2, Arc::new(200u8..))));
    println!("{} {} {}", weight_of(&three, 0), weight_of(&three, 1), weight_of(&three, 3));
    let doubled = static_map(three, |v: u8| v as u16 * 2);
    println!("{}", doubled.pick(7));
}
