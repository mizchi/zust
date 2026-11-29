// std's iterator adapters named with std's type parameters (#266), in fields, signatures, aliases and associated
// types: the prelude declares Map / FilterMap / Scan / MapWhile / FlatMap / Flatten / Peekable / Copied / Cloned with
// the item type besides, which a name with std's parameters gets from what F returns or from I's Item. A Flatten over
// references to sequences is the one `flatten()` makes of them; map_while is not fused, as std's
use std::iter::{Chain, Cloned, Copied, Cycle, Enumerate, Filter, FilterMap, FlatMap, Flatten, Fuse, Inspect, Map, MapWhile, Peekable, Rev, Scan, Skip, SkipWhile, StepBy, Take, TakeWhile, Zip};
use std::slice;

// (fixedbitset: a field)
struct Blocks {
    rest: core::iter::Copied<slice::Iter<'static, usize>>,
}

// (winnow: an associated type)
trait Offsets {
    type IterOffsets: Iterator;
    fn iter_offsets(&self) -> Self::IterOffsets;
}
struct Bytes2<'a>(&'a [u8]);
impl<'a> Offsets for Bytes2<'a> {
    type IterOffsets = Enumerate<Cloned<slice::Iter<'a, u8>>>;
    fn iter_offsets(&self) -> Self::IterOffsets {
        self.0.iter().cloned().enumerate()
    }
}

// (unicode-segmentation: aliases with fn pointers)
type Words<'a> = Filter<Map<slice::Iter<'a, &'a str>, fn(&&'a str) -> &'a str>, fn(&&'a str) -> bool>;
fn words<'a>(v: &'a [&'a str]) -> Words<'a> {
    fn id<'b>(s: &&'b str) -> &'b str {
        *s
    }
    fn nonempty(s: &&str) -> bool {
        !s.is_empty()
    }
    v.iter().map(id as fn(&&'a str) -> &'a str).filter(nonempty as fn(&&'a str) -> bool)
}

// (sharded-slab: FilterMap with a fn pointer)
type Somes<'a> = FilterMap<slice::Iter<'a, Option<u32>>, fn(&'a Option<u32>) -> Option<&'a u32>>;
fn somes(v: &[Option<u32>]) -> Somes<'_> {
    v.iter().filter_map(Option::as_ref)
}

// (prettyplease: Peekable of a parameter, in a generic struct and its impl)
struct Delimited<I: Iterator> {
    first: bool,
    iter: Peekable<I>,
}
impl<I: Iterator> Iterator for Delimited<I> {
    type Item = (bool, bool, I::Item);
    fn next(&mut self) -> Option<Self::Item> {
        let x = self.iter.next()?;
        let first = std::mem::replace(&mut self.first, false);
        Some((first, self.iter.peek().is_none(), x))
    }
}

// (Peekable / Copied / Cloned over an iterator of a type parameter's)
struct Lexer<T> {
    toks: Peekable<std::vec::IntoIter<T>>,
}
impl<T: PartialEq + Copy> Lexer<T> {
    fn runs(&mut self) -> Vec<T> {
        let mut out = vec![];
        while let Some(t) = self.toks.next() {
            while self.toks.peek() == Some(&t) {
                self.toks.next();
            }
            out.push(t);
        }
        out
    }
}
struct View<'a, T: Copy> {
    it: Copied<slice::Iter<'a, T>>,
    names: Cloned<slice::Iter<'a, String>>,
}

// (Copied / Cloned of a parameter)
struct Sum<I> {
    it: Copied<I>,
}
impl<'a, I: Iterator<Item = &'a u32>> Sum<I> {
    fn total(self) -> u32 {
        self.it.sum()
    }
}
fn cloned_strings<'a, I: Iterator<Item = &'a String>>(it: I) -> Cloned<I> {
    it.cloned()
}

// (the rest, in signatures)
fn flat(v: Vec<Vec<u8>>) -> Flatten<std::vec::IntoIter<Vec<u8>>> {
    v.into_iter().flatten()
}
fn flat_map(v: &[u8]) -> FlatMap<slice::Iter<'_, u8>, Vec<u8>, fn(&u8) -> Vec<u8>> {
    fn twice(x: &u8) -> Vec<u8> {
        vec![*x, *x]
    }
    v.iter().flat_map(twice as fn(&u8) -> Vec<u8>)
}
fn scan(v: &[u32]) -> Scan<slice::Iter<'_, u32>, u32, fn(&mut u32, &u32) -> Option<u32>> {
    fn acc(s: &mut u32, x: &u32) -> Option<u32> {
        *s += x;
        Some(*s)
    }
    v.iter().scan(0, acc as fn(&mut u32, &u32) -> Option<u32>)
}
fn map_while(v: &[i32]) -> MapWhile<slice::Iter<'_, i32>, fn(&i32) -> Option<u32>> {
    fn pos(x: &i32) -> Option<u32> {
        u32::try_from(*x).ok()
    }
    v.iter().map_while(pos as fn(&i32) -> Option<u32>)
}
fn misc(v: &[u32]) -> Zip<Chain<Skip<slice::Iter<'_, u32>>, Take<slice::Iter<'_, u32>>>, Zip<Rev<std::ops::Range<u32>>, StepBy<std::ops::Range<u32>>>> {
    v.iter().skip(1).chain(v.iter().take(1)).zip((0..10).rev().zip((0..10).step_by(3)))
}
fn preds(v: &[u32]) -> Fuse<Inspect<SkipWhile<TakeWhile<slice::Iter<'_, u32>, fn(&&u32) -> bool>, fn(&&u32) -> bool>, fn(&&u32)>> {
    fn small(x: &&u32) -> bool {
        **x < 50
    }
    fn tiny(x: &&u32) -> bool {
        **x < 3
    }
    fn show(x: &&u32) {
        print!("<{}>", x);
    }
    v.iter().take_while(small as fn(&&u32) -> bool).skip_while(tiny as fn(&&u32) -> bool).inspect(show as fn(&&u32)).fuse()
}
// (a Flatten over references to sequences)
fn flat_refs(v: &[Vec<u8>]) -> Flatten<slice::Iter<'_, Vec<u8>>> {
    v.iter().flatten()
}
fn flat_slices<'a>(v: &'a [&'a [u16]]) -> Flatten<std::iter::Copied<slice::Iter<'a, &'a [u16]>>> {
    v.iter().copied().flatten()
}
fn cycle(v: &[u8]) -> Take<Cycle<slice::Iter<'_, u8>>> {
    v.iter().cycle().take(5)
}

fn main() {
    static B: [usize; 3] = [1, 2, 3];
    let b = Blocks { rest: B.iter().copied() };
    println!("{:?}", b.rest.collect::<Vec<_>>());
    let s = Bytes2(b"hey");
    println!("{:?}", s.iter_offsets().collect::<Vec<_>>());
    println!("{:?}", words(&["a", "", "b"]).collect::<Vec<_>>());
    println!("{:?}", somes(&[Some(1), None, Some(3)]).collect::<Vec<_>>());
    let d = Delimited { first: true, iter: vec![1, 2, 3].into_iter().peekable() };
    println!("{:?}", d.collect::<Vec<_>>());
    let mut l = Lexer { toks: vec![1, 1, 2, 3, 3, 3, 1].into_iter().peekable() };
    println!("{:?}", l.runs());
    let fs = [1.5f64, 2.5];
    let ns = vec!["n".to_string()];
    let w = View { it: fs.iter().copied(), names: ns.iter().cloned() };
    println!("{:?} {:?}", w.it.collect::<Vec<_>>(), w.names.collect::<Vec<_>>());
    let v = vec![4u32, 5, 6];
    println!("{}", Sum { it: v.iter().copied() }.total());
    let names = vec!["x".to_string(), "y".to_string()];
    println!("{:?}", cloned_strings(names.iter()).collect::<Vec<_>>());
    println!("{:?}", flat(vec![vec![1, 2], vec![], vec![3]]).collect::<Vec<_>>());
    println!("{:?}", flat_map(&[7, 8]).collect::<Vec<_>>());
    println!("{:?}", scan(&[1, 2, 3]).collect::<Vec<_>>());
    println!("{:?}", map_while(&[1, 2, -3, 4]).collect::<Vec<_>>());
    println!("{:?}", misc(&[1, 2, 3]).collect::<Vec<_>>());
    println!("{:?}", preds(&[1, 2, 3, 70, 4]).collect::<Vec<_>>());
    println!("{:?}", cycle(&[1, 2]).collect::<Vec<_>>());
    println!("{:?}", flat_refs(&[vec![1, 2], vec![3]]).collect::<Vec<_>>());
    let (a, b, c): (&[u16], &[u16], &[u16]) = (&[4, 5], &[], &[6]);
    println!("{:?}", flat_slices(&[a, b, c]).collect::<Vec<_>>());
    // (map_while with a closure; not fused: the next after a None asks the iterator again)
    let mut m = [1i32, -1, 2].iter().map_while(|&x| if x > 0 { Some(x * 10) } else { None });
    println!("{:?} {:?} {:?} {:?}", m.next(), m.next(), m.next(), m.next());
    let total: i32 = (1..10).map_while(|x| if x < 5 { Some(x) } else { None }).sum();
    println!("{}", total);
}
