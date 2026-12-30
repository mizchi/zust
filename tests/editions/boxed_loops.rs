// `x.into_iter()` of an array gives references before edition 2021, of a `Box<[T]>` before 2024, and of any other box
// what the box's value gives. A loop over each drops every value once
struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
trait Kind {
    fn kind(&self) -> &'static str;
}
impl Kind for D {
    fn kind(&self) -> &'static str {
        "value"
    }
}
impl<'a> Kind for &'a D {
    fn kind(&self) -> &'static str {
        "reference"
    }
}

fn kind<T: Kind>(t: &T) -> &'static str {
    t.kind()
}

struct Bag(Vec<D>);
impl IntoIterator for Bag {
    type Item = D;
    type IntoIter = std::vec::IntoIter<D>;
    fn into_iter(self) -> std::vec::IntoIter<D> {
        self.0.into_iter()
    }
}
struct Shared(Vec<D>);
impl<'a> IntoIterator for &'a Shared {
    type Item = &'a D;
    type IntoIter = std::slice::Iter<'a, D>;
    fn into_iter(self) -> std::slice::Iter<'a, D> {
        self.0.iter()
    }
}

// (an array given to an `I: IntoIterator` is by value in every edition)
struct Stream<I> {
    iter: I,
}

fn stream<I>(i: I) -> Stream<I::IntoIter>
where
    I: IntoIterator,
{
    Stream { iter: i.into_iter() }
}

fn first<I: IntoIterator>(i: I) -> Option<I::Item> {
    let mut iter = i.into_iter();
    iter.next()
}

// (so are the method calls on a type parameter's value)
fn each<I: IntoIterator>(i: I)
where
    I::Item: Kind,
{
    for x in i.into_iter() {
        println!("each: {}", x.kind());
    }
}

fn every<I: IntoIterator + Clone>(i: &I) -> Vec<I::Item> {
    i.clone().into_iter().collect::<Vec<_>>()
}

// (the elements that `extend` puts in are an array's or a box's own)
fn extended(a: [D; 2], b: Box<[D]>) -> Vec<D> {
    let mut v = Vec::new();
    v.extend(a);
    v.extend(b);
    v
}

#[allow(warnings)]
fn main() {
    for x in stream([D(16), D(17)]).iter {
        println!("stream: {}", kind(&x));
    }
    each([D(20), D(21)]);
    each(vec![D(22), D(23)].into_boxed_slice());
    let mut n: u8 = every(&[1u8, 2]).into_iter().sum();
    n += every(&Box::new([3u8, 4])).into_iter().sum::<u8>();
    println!("every: {n}");
    for x in extended([D(24), D(25)], vec![D(26)].into()) {
        println!("extended: {}", kind(&x));
    }
    println!("first: {}", kind(&first([D(18), D(19)]).unwrap()));
    let a = [D(1), D(2)];
    for x in a.into_iter() {
        println!("array: {}", kind(&x));
    }
    let b: Box<[D]> = vec![D(3), D(4)].into_boxed_slice();
    for x in b.into_iter() {
        println!("boxed slice: {}", kind(&x));
    }
    let b = Box::new([D(5), D(6)]);
    for x in b.into_iter() {
        println!("boxed array: {}", kind(&x));
    }
    let b = Box::new(vec![D(7), D(8)]);
    for x in b.into_iter() {
        println!("boxed vec: {}", kind(&x));
    }
    let b = Box::new(Box::new(vec![D(9)]));
    for x in b.into_iter() {
        println!("twice boxed vec: {}", kind(&x));
    }
    let b = Box::new(Bag(vec![D(10)]));
    for x in b.into_iter() {
        println!("boxed bag: {}", kind(&x));
    }
    let b = Box::new(Shared(vec![D(11)]));
    for x in b.into_iter() {
        println!("boxed shared: {}", kind(&x));
    }
    let b = Box::new(vec![D(12), D(13)].into_iter());
    for x in b.into_iter() {
        println!("boxed iterator: {}", kind(&x));
        break;
    }
    let b: Box<dyn Iterator<Item = D>> = Box::new(vec![D(14)].into_iter());
    for x in b.into_iter() {
        println!("boxed dyn: {}", kind(&x));
    }
    let b = Box::new(Some(D(15)));
    for x in b.into_iter() {
        println!("boxed option: {}", kind(&x));
    }
    println!("end");
}
