// A bound's associated type is the bound trait's, also when another trait gives the type one of the same name: in
// bodies, signatures, default methods, closures, bounds, objects and constants; std's traits' too.
use std::fmt::Debug;

#[derive(Clone, Copy, Debug, PartialEq)]
struct K(u32);

trait Lab {
    type Item;
    type Output;
    type Err;
}
impl Lab for K {
    type Item = bool;
    type Output = [bool; 3];
    type Err = char;
}
impl Lab for u32 {
    type Item = bool;
    type Output = [bool; 3];
    type Err = char;
}

trait Src {
    type Item: Debug + Clone;
    fn get(&self) -> Self::Item;
    fn twice(&self) -> Vec<Self::Item> {
        let first: Self::Item = self.get();
        let again = |x: &Self::Item| -> Self::Item { x.clone() };
        let second = again(&first);
        vec![first, second]
    }
}
impl Src for K {
    type Item = u64;
    fn get(&self) -> u64 {
        self.0 as u64 + 1
    }
}

trait Conv<T> {
    fn conv(t: T) -> Self;
}
impl Conv<u64> for String {
    fn conv(t: u64) -> String {
        format!("u64 {t}")
    }
}
impl Conv<bool> for String {
    fn conv(t: bool) -> String {
        format!("bool {t}")
    }
}

struct Pair<C: Src> {
    a: C::Item,
    b: Option<C::Item>,
}

struct Ahead<I: IntoIterator> {
    rest: I::IntoIter,
    next: Option<I::Item>,
}
impl<I: IntoIterator> Ahead<I> {
    fn new(items: I) -> Self {
        let mut rest = items.into_iter();
        let next = rest.next();
        Ahead { rest, next }
    }
    fn take(&mut self) -> Option<I::Item> {
        std::mem::replace(&mut self.next, self.rest.next())
    }
}
struct Step<I>(<I as Iterator>::Item, I)
where
    I: Iterator;
impl Lab for std::ops::Range<u32> {
    type Item = bool;
    type Output = [bool; 3];
    type Err = char;
}

fn sink(f: &dyn Fn(u64) -> String, x: u64) -> String {
    f(x)
}

fn body<C: Src<Item = u64>>(c: &C) -> String {
    let x: C::Item = c.get();
    let f = |y: C::Item| -> String { <String as Conv<C::Item>>::conv(y) };
    let o: &dyn Fn(C::Item) -> String = &f;
    format!("{} {} {}", f(x), sink(o, x), std::mem::size_of::<C::Item>())
}

fn pair<C: Src>(c: &C) -> Pair<C> {
    Pair { a: c.get(), b: Some(c.get()) }
}

fn conv<C: Src, W: Conv<C::Item>>(c: &C) -> W {
    W::conv(c.get())
}

fn call<C: Src, F: Fn(C::Item) -> String>(c: &C, f: F) -> String {
    f(c.get())
}

impl std::ops::Add for K {
    type Output = u32;
    fn add(self, o: K) -> u32 {
        self.0 + o.0
    }
}
impl std::ops::Not for K {
    type Output = bool;
    fn not(self) -> bool {
        self.0 == 0
    }
}
impl std::str::FromStr for K {
    type Err = u8;
    fn from_str(s: &str) -> Result<K, u8> {
        if s.is_empty() { Err(9) } else { Ok(K(s.len() as u32)) }
    }
}
impl IntoIterator for K {
    type Item = u16;
    type IntoIter = std::vec::IntoIter<u16>;
    fn into_iter(self) -> std::vec::IntoIter<u16> {
        vec![self.0 as u16, 7].into_iter()
    }
}

fn sum<C: std::ops::Add + Copy>(c: C) -> C::Output {
    let r: C::Output = c + c;
    r
}
fn sum_by<C: std::ops::Add + Copy, F: Fn(C::Output) -> String>(c: C, f: F) -> String {
    f(c + c)
}
fn not<C: std::ops::Not>(c: C) -> <C as std::ops::Not>::Output {
    !c
}
fn parse<C: std::str::FromStr>(s: &str) -> Result<C, C::Err> {
    let r: Result<C, C::Err> = s.parse::<C>();
    r
}
fn first<C: IntoIterator>(c: C) -> C::Item {
    let mut all: Vec<C::Item> = c.into_iter().collect();
    all.remove(0)
}

// A method's argument is typed by the receiver's bound, whose argument is an associated type
trait Service<R> {
    type Response;
}
trait Make<Target> {
    type Service;
}
impl<T, Target, S> Make<Target> for T
where
    T: for<'a> Service<&'a Target, Response = S>,
{
    type Service = S;
}
struct Mk;
impl<'t> Service<&'t ()> for Mk {
    type Response = u16;
}
struct Task<S>(Option<S>);
impl<S> Task<S> {
    fn new() -> Self {
        Task(None)
    }
}
trait Exec<S> {
    fn go(&mut self, t: Task<S>) -> usize {
        std::mem::size_of::<S>() + t.0.is_some() as usize
    }
}
struct Ex;
impl<S> Exec<S> for Ex {}
struct Server<S, E>(S, E);
impl<S: Make<()>, E: Exec<S::Service>> Server<S, E> {
    fn serve(&mut self) -> usize {
        let task = Task::new();
        self.1.go(task)
    }
}
fn serve_by<S: Make<()>, E: Exec<<S as Make<()>>::Service>>(_: S, mut e: E) -> usize {
    let task = Task::new();
    e.go(task)
}

fn main() {
    let k = K(4);
    println!("{}", body(&k));
    println!("{:?}", k.twice());
    let p = pair(&k);
    println!("{:?} {:?}", p.a, p.b);
    println!("{}", conv::<K, String>(&k));
    println!("{}", call(&k, |x| format!("{}", x + 1)));
    println!("{} {}", sum(k), sum(5u32));
    println!("{} {}", sum_by(k, |x| (x + 1).to_string()), sum_by(5u32, |x| (x + 1).to_string()));
    println!("{} {}", not(k), not(0u32));
    println!("{:?} {:?} {:?}", parse::<K>("abc"), parse::<K>(""), parse::<u32>("12"));
    println!("{:?} {:?}", first(k), first(vec!['a', 'b']));
    let mut ahead = Ahead::new(k);
    println!("{:?} {:?} {:?}", ahead.take(), ahead.take(), ahead.take());
    let mut range = 2..5u32;
    let step = Step(range.next().unwrap(), range);
    println!("{} {:?}", step.0, step.1);
    let y: <u32 as std::ops::Add>::Output = 3;
    println!("{}", y.pow(2));
    println!("{} {}", Server(Mk, Ex).serve(), serve_by(Mk, Ex));
}
