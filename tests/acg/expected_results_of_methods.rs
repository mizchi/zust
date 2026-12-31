// What is expected of a method call's result tells the parameters that its receiver leaves open, and its arguments are
// coerced to it; a closure for a fn pointer, or in an `Rc` or an `Arc` expected as an object's, gives what that gives
#![allow(warnings)]
use std::cell::{Cell, LazyCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

trait Shape {
    fn area(&self) -> u32;
}
struct Square(u32);
struct Line(u32);
impl Shape for Square {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
}
impl Shape for Line {
    fn area(&self) -> u32 {
        self.0
    }
}
impl Drop for Line {
    fn drop(&mut self) {
        println!("drop line {}", self.0);
    }
}
type Boxed = Box<dyn Shape>;

struct Plan<T> {
    items: Vec<T>,
    last: Option<T>,
}
impl<T> Plan<T> {
    fn new() -> Self {
        Plan { items: Vec::new(), last: None }
    }
    fn with(mut self, t: T) -> Self {
        self.items.push(t);
        self
    }
    fn made(mut self, f: fn() -> T) -> Self {
        self.items.push(f());
        self
    }
    fn put(&mut self, t: T) -> Option<T> {
        self.last.replace(t)
    }
    fn or(self, t: T) -> T {
        self.last.unwrap_or(t)
    }
}
fn total(v: &[Boxed]) -> u32 {
    v.iter().map(|s| s.area()).sum()
}

fn builders() {
    let one: Plan<Boxed> = Plan::new().with(Box::new(Square(2)));
    println!("{}", total(&one.items));
    let maybe: Plan<Option<Boxed>> = Plan::new().with(Some(Box::new(Line(3))));
    println!("{}", maybe.items[0].as_ref().unwrap().area());
    let made: Plan<Option<Boxed>> = Plan::new().made(|| Some(Box::new(Square(3))));
    println!("{}", made.items[0].as_ref().unwrap().area());
    let own = String::from("own");
    let words: Plan<&str> = Plan::new().with(&own);
    let bytes: Plan<Option<&[u8]>> = Plan::new().with(Some(&[1, 2, 3]));
    println!("{:?} {:?}", words.items, bytes.items);
    let mut plan = Plan::new();
    let old: Option<Boxed> = plan.put(Box::new(Line(4)));
    println!("{} {}", old.is_none(), plan.last.as_ref().unwrap().area());
    let shape: Boxed = Plan::new().or(Box::new(Square(4)));
    println!("{}", shape.area());
    let plans: Vec<Plan<Boxed>> = vec![Plan::new().with(Box::new(Square(1))), Plan::new().with(Box::new(Line(5)))];
    println!("{}", plans.iter().map(|p| total(&p.items)).sum::<u32>());
}

fn standard(first: bool) -> Option<Boxed> {
    let shape: Boxed = None.unwrap_or(Box::new(Line(6)));
    println!("{}", shape.area());
    let own = String::from("text");
    let word: Option<&str> = None.or(Some(&own));
    let short: &str = None.unwrap_or(&own);
    println!("{:?} {}", word, short);
    let mut shapes = HashMap::new();
    let old: Option<Boxed> = shapes.insert(1u8, Box::new(Square(5)));
    shapes.insert(2, Box::new(Line(7)));
    println!("{} {} {}", old.is_none(), shapes[&1].area(), shapes[&2].area());
    let mut lists = BTreeMap::new();
    let list: &mut Vec<Boxed> = lists.entry("a").or_insert(vec![Box::new(Square(6))]);
    list.push(Box::new(Line(8)));
    println!("{}", total(&lists["a"]));
    let cell = Cell::new(None);
    let old: Option<&dyn Debug> = cell.replace(Some(&own));
    println!("{:?} {:?}", old, cell.get());
    if first {
        return None.or(Some(Box::new(Line(9))));
    }
    match own.len() {
        4 => None.or(Some(Box::new(Square(7)))),
        _ => None,
    }
}

static WORD: LazyLock<Option<Box<dyn Debug + Send + Sync>>> = LazyLock::new(|| Some(Box::new("lazy")));
thread_local! {
    static SHAPE: RefCell<Boxed> = RefCell::new(Box::new(Square(8)));
    static WORDS: RefCell<Vec<&'static str>> = RefCell::new({ let mut v: Vec<&'static str> = vec!["a"]; v.push("b"); v });
    static QUOTES: (char, u8) = ('\'', b'\'');
}

fn closures() {
    let lazy: LazyCell<Option<Boxed>> = LazyCell::new(|| Some(Box::new(Line(10))));
    println!("{:?} {}", *WORD, lazy.as_ref().unwrap().area());
    SHAPE.with(|s| println!("{}", s.borrow().area()));
    SHAPE.with(|s| *s.borrow_mut() = Box::new(Square(9)));
    SHAPE.with(|s| println!("{}", s.borrow().area()));
    WORDS.with(|w| println!("{:?}", w.borrow()));
    QUOTES.with(|q| println!("{:?}", q));
    let n = 3u8;
    let give: Rc<dyn Fn(u8) -> Option<Box<dyn Debug>>> = Rc::new(move |x| if x > n { Some(Box::new(x)) } else { None });
    let keep: Arc<dyn Fn() -> Box<dyn Debug>> = Arc::new({ let word = String::from("kept"); move || Box::new(word.clone()) });
    println!("{:?} {:?} {:?}", give(4), give(1), keep());
    let length: Arc<dyn Fn(&str) -> usize> = Arc::new(move |s: &str| s.len() + n as usize) as Arc<_>;
    println!("{} {}", length("four"), Box::new(n) as Box<_>);
}

struct Bytes(Vec<u8>);
impl Deref for Bytes {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        println!("deref");
        &self.0
    }
}
impl DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        println!("deref_mut");
        &mut self.0
    }
}

fn conversions(bytes: &[u8]) {
    let mut some = Some(Bytes(vec![1]));
    if let Some(v) = some.as_deref_mut() {
        v.push(2);
    }
    let other = vec![7u8];
    println!("{:?} {}", some.as_deref().map(Vec::as_slice), some.as_deref().unwrap_or(&other).len());
    let mut result: Result<Bytes, u8> = Ok(Bytes(vec![3]));
    result.as_deref_mut().unwrap().push(4);
    println!("{:?} {:?}", result.as_deref(), Err::<Bytes, u8>(5).as_deref_mut());
    println!("{}", u32::from_le_bytes(std::convert::TryInto::<[u8; 4]>::try_into(bytes).unwrap()));
    println!("{:?} {:?}", std::convert::TryInto::<char>::try_into(65u32).ok(), std::convert::TryInto::<u8>::try_into(300u32).is_err());
}

fn quotes(s: &str) -> usize {
    let all = ['\'','{','}','"','\''];
    s.chars().filter(|c| matches!(c, '\''|'"'|'\\') || all.contains(c)).count()
}

fn main() {
    builders();
    println!("{}", standard(true).unwrap().area());
    println!("{}", standard(false).unwrap().area());
    closures();
    conversions(&[1, 1, 0, 0]);
    println!("{}", quotes("it's {a} \"b\" \\"));
}
