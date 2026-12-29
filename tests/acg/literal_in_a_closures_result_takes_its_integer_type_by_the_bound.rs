use std::fmt;
use std::ops::{Range, RangeFrom};
use std::sync::Arc;

trait Strategy {
    type Value: fmt::Debug;
    fn pick(&self, seed: u32) -> Self::Value;
    fn prop_flat_map<S: Strategy, F: Fn(Self::Value) -> S>(self, fun: F) -> Flatten<Map<Self, F>>
    where
        Self: Sized,
    {
        Flatten { source: Map { source: self, fun: Arc::new(fun) } }
    }
}

#[derive(Clone, Copy, Debug)]
struct Just<T>(T);
impl<T: Clone + fmt::Debug> Strategy for Just<T> {
    type Value = T;
    fn pick(&self, _: u32) -> T {
        self.0.clone()
    }
}
impl Strategy for Range<u8> {
    type Value = u8;
    fn pick(&self, s: u32) -> u8 {
        self.start + (s as u8 % (self.end - self.start))
    }
}
impl<A: Strategy, B: Strategy> Strategy for (A, B) {
    type Value = (A::Value, B::Value);
    fn pick(&self, s: u32) -> Self::Value {
        (self.0.pick(s), self.1.pick(s + 1))
    }
}

struct Map<S, F> {
    source: S,
    fun: Arc<F>,
}
impl<S: Strategy, O: fmt::Debug, F: Fn(S::Value) -> O> Strategy for Map<S, F> {
    type Value = O;
    fn pick(&self, s: u32) -> O {
        (self.fun)(self.source.pick(s))
    }
}

struct Flatten<S> {
    source: S,
}
impl<S: Strategy> Strategy for Flatten<S>
where
    S::Value: Strategy,
{
    type Value = <S::Value as Strategy>::Value;
    fn pick(&self, s: u32) -> Self::Value {
        self.source.pick(s).pick(s)
    }
}

impl Strategy for RangeFrom<u8> {
    type Value = u8;
    fn pick(&self, s: u32) -> u8 {
        self.start.wrapping_add(s as u8)
    }
}
type WA<T> = (u32, Arc<T>);
#[derive(Debug)]
struct TupleUnion<T>(T);
impl<T> TupleUnion<T> {
    fn new(t: T) -> Self {
        TupleUnion(t)
    }
}
impl<A: Strategy, B: Strategy<Value = A::Value>> Strategy for TupleUnion<(WA<A>, WA<B>)> {
    type Value = A::Value;
    fn pick(&self, s: u32) -> A::Value {
        if (self.0).0 .0 > (self.0).1 .0 + s { (self.0).0 .1.pick(s) } else { (self.0).1 .1.pick(s) }
    }
}
trait MapFn<T> {
    type Output: fmt::Debug;
    fn apply(&self, t: T) -> Self::Output;
}
struct SMap<S, F> {
    source: S,
    fun: F,
}
impl<S: Strategy, F: Clone + MapFn<S::Value>> Strategy for SMap<S, F> {
    type Value = F::Output;
    fn pick(&self, s: u32) -> F::Output {
        self.fun.apply(self.source.pick(s))
    }
}
impl<I, O: fmt::Debug> MapFn<I> for fn(I) -> O {
    type Output = O;
    fn apply(&self, x: I) -> O {
        self(x)
    }
}
fn static_map<S: Strategy, O: fmt::Debug>(strat: S, fun: fn(S::Value) -> O) -> SMap<S, fn(S::Value) -> O> {
    SMap { source: strat, fun }
}

#[derive(Debug)]
enum El {
    B2([u8; 2]),
}

fn b2(a: (u8, u8)) -> El {
    El::B2([a.0, a.1])
}

fn main() {
    let byte0 = 0xE0u8..0xF0u8;
    let start_byte = 1u8;
    // (a closure's result that is an instance of the union: the weights are the impl's u32)
    let direct = byte0.clone().prop_flat_map(move |x| {
        TupleUnion::new(((1, Arc::new(start_byte..x.wrapping_sub(0x40))), (1, Arc::new(0xC0u8..))))
    });
    println!("{:?}", direct.pick(3));
    // (one inside a tuple, through the impl for the tuple)
    let pair = byte0.clone().prop_flat_map(move |x| {
        (Just(x), TupleUnion::new(((1, Arc::new(start_byte..0xA0u8)), (2, Arc::new(0xC0u8..)))))
    });
    println!("{:?}", pair.pick(3));
    // (and one of each arm of a match, mapped by a fn of the tuple of bytes)
    let arms = byte0.clone().prop_flat_map(move |x| {
        (
            Just(x),
            match x {
                0xE0u8 => TupleUnion::new(((1, Arc::new(start_byte..0xA0u8)), (1, Arc::new(0xC0u8..)))),
                _ => TupleUnion::new(((3, Arc::new(start_byte..0x80u8)), (1, Arc::new(0xA0u8..)))),
            },
        )
    });
    let mapped = static_map(arms, b2);
    println!("{:?} {:?}", mapped.pick(3), mapped.pick(1));
}
