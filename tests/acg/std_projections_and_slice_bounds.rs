// std's associated types at the types a generic fn is called with, and the literals that a bound to a slice decides
use std::borrow::{Borrow, BorrowMut};
use std::str::FromStr;

// (bool's FromStr, through a generic parse the call's expected type decides)
fn parse_all<T: FromStr>(s: &str) -> Result<Vec<T>, T::Err> {
    s.split_whitespace().map(|p| p.parse::<T>()).collect()
}

fn one<T: FromStr>(s: &str) -> Result<T, T::Err> {
    s.parse::<T>()
}

// (`<[T] as ToOwned>::Owned` is a Vec, and a sized Clone type's is itself)
fn owned_all<T: ToOwned + ?Sized>(v: &[&T]) -> Vec<T::Owned> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

fn largest(b: impl AsRef<[u8]>) -> u8 {
    b.as_ref().iter().copied().max().unwrap_or(0)
}

fn first<B: AsRef<[u8]>>(b: B) -> u8 {
    b.as_ref()[0]
}

fn sum16<B: AsRef<[i16]> + ?Sized>(b: &B) -> i16 {
    b.as_ref().iter().sum()
}

fn set_first<B: AsMut<[u8]>>(mut b: B) -> u8 {
    b.as_mut()[0] = 250;
    b.as_mut()[0]
}

fn borrowed<B: Borrow<[u32]>>(b: B) -> u32 {
    b.borrow().iter().sum()
}

fn doubled<B: BorrowMut<[f32]>>(mut b: B) -> f32 {
    for x in b.borrow_mut().iter_mut() {
        *x *= 2.0;
    }
    b.borrow().iter().sum()
}

fn to_vec<T: Into<Vec<u8>>>(t: T) -> u8 {
    let v: Vec<u8> = t.into();
    v[0]
}

fn main() {
    let c: Result<Vec<bool>, _> = parse_all("true false");
    let d: Result<bool, _> = one("false");
    let e: Result<bool, _> = one("maybe");
    println!("{:?} {:?} {}", c, d, e.is_err());

    let s = owned_all::<[u8]>(&[&[1u8, 2][..], &[3][..]]);
    let n = owned_all::<u8>(&[&4, &5]);
    let t = owned_all::<String>(&[&String::from("x")]);
    let u = owned_all::<str>(&["y"]);
    println!("{:?} {:?} {:?} {:?}", s, n, t, u);

    println!("{} {} {} {} {}", largest(vec![1, 200]), largest([9, 3]), largest(&[7, 8]), largest(vec![6; 2]), largest(&vec![4, 5][..]));
    println!("{} {} {}", first(vec![130]), first([255, 0]), sum16(&[300, -1]));
    println!("{} {} {} {}", set_first(vec![1, 2]), borrowed(vec![1, 2, 3]), doubled(vec![0.5, 1.25]), to_vec([200, 1]));

    // (a scalar's `to_owned()` in a closure is the value, and an `&&u8`'s the `&u8`)
    let g = |y: &u8| y.to_owned();
    let h = |c: &char| c.to_owned();
    let w: Vec<u8> = [7u8, 8].iter().map(g).collect();
    let refs: Vec<&u8> = w.iter().collect();
    let r: Vec<&u8> = refs.iter().map(|x| x.to_owned()).collect();
    println!("{:?} {} {:?}", w, h(&'z'), r);
}
