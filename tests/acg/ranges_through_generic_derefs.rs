// A range of a type whose `Deref` target names the impl's parameters (`Vec<T>`, `[T; N]`, `T`, an associated type) is a
// range of what this instance derefs to, and goes through `deref_mut` where it is written to: d and m tell which.
use std::ops::{Deref, DerefMut};

struct V<T>(Vec<T>);
impl<T> Deref for V<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        print!("d");
        &self.0
    }
}
impl<T> DerefMut for V<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        print!("m");
        &mut self.0
    }
}

struct A<T, const N: usize>([T; N]);
impl<T, const N: usize> Deref for A<T, N> {
    type Target = [T; N];
    fn deref(&self) -> &[T; N] {
        print!("d");
        &self.0
    }
}
impl<T, const N: usize> DerefMut for A<T, N> {
    fn deref_mut(&mut self) -> &mut [T; N] {
        print!("m");
        &mut self.0
    }
}

struct W<T>(T);
impl<T> Deref for W<T> {
    type Target = T;
    fn deref(&self) -> &T {
        print!("d");
        &self.0
    }
}
impl<T> DerefMut for W<T> {
    fn deref_mut(&mut self) -> &mut T {
        print!("m");
        &mut self.0
    }
}

trait Form {
    type Seq: ?Sized;
}
struct Bytes;
impl Form for Bytes {
    type Seq = [u8];
}
struct Text;
impl Form for Text {
    type Seq = str;
}
struct P<F: Form>(Box<F::Seq>);
impl<F: Form> Deref for P<F> {
    type Target = F::Seq;
    fn deref(&self) -> &F::Seq {
        print!("d");
        &self.0
    }
}
impl<F: Form> DerefMut for P<F> {
    fn deref_mut(&mut self) -> &mut F::Seq {
        print!("m");
        &mut self.0
    }
}

macro_rules! each {
    ($s:expr) => {{
        let mut s = $s;
        println!(" {} {:?} {}", s[1..].len(), s[..2].iter().rev().collect::<Vec<_>>(), s[1..][..2].len());
        println!(" {:?} {}", s[..].split_at(1).1.first(), s[1..=2].contains(&9));
        s[..2].fill(7);
        s[1..].sort();
        s[..].swap(0, 1);
        println!(" {:?}", &s[..]);
        s[..2].copy_from_slice(&[5, 6]);
        let part = &mut s[1..];
        part[0] = 8;
        for x in s[1..].iter_mut() {
            *x += 1;
        }
        for (i, x) in s[..2].iter_mut().enumerate().rev() {
            *x += i as u8;
        }
        for x in &mut s[2..] {
            *x += 1;
        }
        for x in &s[2..] {
            print!(" {x}");
        }
        println!(" {:?}", s[..].to_vec());
    }};
}

fn head<F: Form<Seq = [u8]>>(p: &P<F>) -> usize {
    p[1..].len()
}

fn main() {
    each!(V(vec![3u8, 1, 2, 9]));
    each!(A([3u8, 1, 2, 9]));
    each!(W([3u8, 1, 2, 9]));
    each!(W(vec![3u8, 1, 2, 9]));
    each!(W(W([3u8, 1, 2, 9])));
    each!(P::<Bytes>(Box::new([3, 1, 2, 9])));
    each!(Box::new(P::<Bytes>(Box::new([3, 1, 2, 9]))));
    let text = P::<Text>("words".into());
    println!(" {} {}", text[1..].len(), &text[..3]);
    println!(" {}", head(&P::<Bytes>(Box::new([1, 2, 3]))));
}
