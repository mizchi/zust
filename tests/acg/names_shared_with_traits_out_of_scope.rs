// A method, an associated type or an fn's name that another trait of the program declares too, where that trait is not
// in scope or has no impl for the receiver (image 0.25's dependencies)

// a `Seek` bound of a program that calls no method of Seek
mod seek_bound {
    use std::io::{Cursor, Seek, Write};
    fn a(mut w: impl Write + Seek) -> usize {
        w.write(b"xy").unwrap()
    }
    pub fn main() {
        println!("{}", a(Cursor::new(vec![0u8; 4])));
    }
}

// the own method of a `&f64` beside a blanket trait's that is not in scope
mod mul_add {
    mod nt {
        pub trait MulAdd<A = Self, B = Self> {
            type Output;
            fn mul_add(self, a: A, b: B) -> Self::Output;
        }
        impl MulAdd for f64 {
            type Output = f64;
            fn mul_add(self, a: f64, b: f64) -> f64 {
                self * a + b
            }
        }
        impl MulAdd for i32 {
            type Output = i32;
            fn mul_add(self, a: i32, b: i32) -> i32 {
                self * a + b
            }
        }
        pub trait Float: Copy {
            fn mul_add(self, a: Self, b: Self) -> Self;
        }
        impl Float for f64 {
            fn mul_add(self, a: f64, b: f64) -> f64 {
                f64::mul_add(self, a, b)
            }
        }
        pub trait Real: Copy {
            fn mul_add(self, a: Self, b: Self) -> Self;
            fn cbrt(self) -> Self;
        }
        impl<T: Float> Real for T {
            fn mul_add(self, a: T, b: T) -> T {
                Float::mul_add(self, a, b)
            }
            fn cbrt(self) -> T {
                self
            }
        }
        impl Float for f32 {
            fn mul_add(self, a: f32, b: f32) -> f32 {
                f32::mul_add(self, a, b)
            }
        }
    }
    fn solve(a: &[f64], x: &mut [f64], b: &[f64], n: usize) {
        for i in (0..n).rev() {
            unsafe {
                let mut c = 0.0f64;
                for j in (i + 1)..n {
                    c = a.get_unchecked(i * n + j).mul_add(*x.get_unchecked(j), c);
                }
                *x.get_unchecked_mut(i) = (*b.get_unchecked(i) - c) / *a.get_unchecked(i * n + i);
            }
        }
    }
    pub fn main() {
        let mut x = [0.0; 2];
        solve(&[1.0, 2.0, 0.0, 4.0], &mut x, &[5.0, 8.0], 2);
        println!("{:?}", x);
        println!(
            "{} {}",
            nt::MulAdd::mul_add(2, 3, 4),
            <f32 as nt::Float>::mul_add(1.0, 2.0, 3.0)
        );
    }
}

// `Iterator::sum` beside a program trait's `sum`
mod own_sum {
    use std::iter::Sum;
    use std::ops::Add;
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Rgb<T> {
        r: T,
        g: T,
    }
    impl<T: Add<Output = T>> Add for Rgb<T> {
        type Output = Rgb<T>;
        fn add(self, o: Self) -> Rgb<T> {
            Rgb {
                r: self.r + o.r,
                g: self.g + o.g,
            }
        }
    }
    impl<T> Sum<Rgb<T>> for Rgb<T>
    where
        T: Default + Add<Output = T>,
    {
        fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
            iter.fold(Rgb::default(), Add::add)
        }
    }
    trait Par: Sized {
        type Item;
        fn next_par(&mut self) -> Option<Self::Item>;
        fn sum<S: Sum<Self::Item>>(mut self) -> S {
            std::iter::from_fn(|| self.next_par()).sum()
        }
    }
    struct Count(u8);
    impl Par for Count {
        type Item = u8;
        fn next_par(&mut self) -> Option<u8> {
            self.0 = self.0.checked_sub(1)?;
            Some(self.0)
        }
    }
    pub fn main() {
        let v = vec![Rgb { r: 1u16, g: 2 }, Rgb { r: 3, g: 4 }];
        let s: Rgb<u16> = v.iter().map(|p| *p).sum();
        let t = v.into_iter().sum::<Rgb<u16>>();
        let c: u8 = Count(5).sum();
        println!("{s:?} {t:?} {c}");
    }
}

// `len` of an array beside a generic trait's that is not in scope
mod array_len {
    mod pool {
        use std::borrow::BorrowMut;
        pub trait PoolIndex<T>: BorrowMut<[usize]> {
            type Item;
            fn pick(&self, pool: &[T]) -> Self::Item
            where
                T: Clone;
            fn len(&self) -> usize {
                self.borrow().len() + 100
            }
        }
        impl<T, const K: usize> PoolIndex<T> for [usize; K] {
            type Item = [T; K];
            fn pick(&self, pool: &[T]) -> [T; K]
            where
                T: Clone,
            {
                self.map(|i| pool[i].clone())
            }
        }
        impl<T> PoolIndex<T> for Vec<usize> {
            type Item = Vec<T>;
            fn pick(&self, pool: &[T]) -> Vec<T>
            where
                T: Clone,
            {
                self.iter().map(|&i| pool[i].clone()).collect()
            }
        }
        pub fn picked<T: Clone, P: PoolIndex<T>>(p: &P, v: &[T]) -> (usize, P::Item) {
            (p.len(), p.pick(v))
        }
    }
    fn count(i: usize) -> usize {
        let bounds = [3, 12, 29];
        if i == bounds[0] {
            return 0;
        }
        bounds.len()
    }
    pub fn main() {
        let v = vec![1usize, 2];
        println!("{} {}", count(1), v.len());
        let (n, s) = pool::picked(&[1usize, 0], &["a", "b"]);
        let (m, t) = pool::picked(&v, &["a", "b", "c"]);
        println!("{n} {s:?} {m} {t:?}");
    }
}

// `self.borrow()` through a supertrait's bound
mod own_borrow {
    use std::borrow::BorrowMut;
    pub trait Pool: BorrowMut<[usize]> {
        fn count(&self) -> usize {
            self.borrow().len() + 100
        }
        fn first(&self) -> usize {
            self.borrow()[0]
        }
    }
    impl<const K: usize> Pool for [usize; K] {}
    impl Pool for Vec<usize> {}
    pub fn main() {
        println!("{} {}", [1usize, 2].count(), vec![1usize].count());
        println!("{} {}", [1usize, 2].first(), vec![1usize].first());
    }
}

// a trait's provided fn of a number, called in a closure
mod own_static {
    use std::io::Read;
    trait Data: Sized + Default + Clone {
        fn one(read: &mut impl Read) -> Option<Self>;
        fn many(read: &mut impl Read, n: usize) -> Option<Vec<Self>> {
            (0..n).map(|_| Self::one(read)).collect()
        }
        fn plain(n: usize) -> Option<Vec<Self>> {
            Some(vec![Self::default(); n])
        }
    }
    impl Data for u8 {
        fn one(read: &mut impl Read) -> Option<Self> {
            let mut b = [0];
            read.read_exact(&mut b).ok()?;
            Some(b[0])
        }
    }
    fn a(read: &mut impl Read) -> usize {
        let mut f = |n: usize| u8::many(read, n);
        f(2).map_or(0, |v| v.len())
    }
    fn b() -> usize {
        let f = |n: usize| u8::plain(n);
        f(2).map_or(0, |v| v.len())
    }
    fn c<'a>(mut read: &'a [u8]) -> usize {
        let mut f = |n: usize| u8::many(&mut read, n);
        f(2).map_or(0, |v| v.len())
    }
    fn d<R: Read>(read: &mut R) -> usize {
        let mut f = |_: usize| u8::one(read);
        f(2).map_or(0, |v| v as usize)
    }
    pub fn main() {
        println!(
            "{} {} {} {}",
            a(&mut &[1u8, 2, 3][..]),
            b(),
            c(&[1, 2, 3]),
            d(&mut &[1u8, 2, 3][..])
        );
    }
}

// a method of an impl for `&mut Vec<T>` on a field, not one of what the Vec derefs to
mod vec_deref {
    #[allow(unused_imports)]
    use core::pin::Pin;
    trait Dr {
        type It: Iterator;
        fn dr(self) -> Self::It;
    }
    impl<'a, T: Clone> Dr for &'a mut Vec<T> {
        type It = std::vec::IntoIter<T>;
        fn dr(self) -> Self::It {
            self.clone().into_iter()
        }
    }
    struct W<T> {
        vec: Vec<T>,
    }
    impl<T: Clone> W<T> {
        fn go(mut self) -> usize {
            self.vec.dr().count()
        }
    }
    pub fn main() {
        println!("{}", W { vec: vec![1u8, 2] }.go());
    }
}

// the inherent `u16::from_le_bytes` as a value beside a trait's
mod from_le_bytes {
    mod n {
        pub trait FromBytes: Sized {
            type Bytes;
            fn from_le_bytes(bytes: &Self::Bytes) -> Self;
            fn from_be_bytes(bytes: &Self::Bytes) -> Self;
        }
        impl FromBytes for u16 {
            type Bytes = [u8; 2];
            fn from_le_bytes(bytes: &[u8; 2]) -> u16 {
                <u16>::from_le_bytes(*bytes)
            }
            fn from_be_bytes(bytes: &[u8; 2]) -> u16 {
                <u16>::from_be_bytes(*bytes)
            }
        }
    }
    fn m(data: &[u8]) -> u16 {
        if let [1, rest @ ..] = data {
            if let Ok(r) = rest.try_into().map(u16::from_le_bytes) {
                return r;
            }
        }
        0
    }
    pub fn main() {
        println!("{} {}", m(&[1, 2, 3]), m(&[1]));
        println!("{:?}", <u16 as n::FromBytes>::from_be_bytes(&[1, 2]));
    }
}

// `into` of a tuple beside a program trait's `into` (nom's Parser)
mod tuple_into {
    mod p {
        pub struct Conv<F>(pub F);
        pub trait Parser<I> {
            type Output;
            fn run(&mut self, i: I) -> Self::Output;
            fn into(self) -> Conv<Self>
            where
                Self: Sized,
            {
                Conv(self)
            }
        }
        impl<I: Clone, A: Parser<I>, B: Parser<I>, C: Parser<I>> Parser<I> for (A, B, C) {
            type Output = (A::Output, B::Output, C::Output);
            fn run(&mut self, i: I) -> Self::Output {
                (self.0.run(i.clone()), self.1.run(i.clone()), self.2.run(i))
            }
        }
    }
    #[derive(Clone, Copy)]
    enum Cm {
        A,
        B,
    }
    struct E {
        m: Cm,
    }
    fn a(px: &u8) -> (u8, u8, u8) {
        (*px, 1, 2)
    }
    fn b(px: &u8) -> (u8, u8, u8) {
        (2, 1, *px)
    }
    impl E {
        fn go(&self, buf: &[u8]) -> usize {
            let planes = buf.iter().map(|px| match self.m {
                Cm::A => a(px).into(),
                Cm::B => b(px).into(),
            });
            self.raw(planes)
        }
        fn raw(&self, planes: impl IntoIterator<Item = [u8; 3]>) -> usize {
            planes.into_iter().map(|p| p[0] as usize).sum()
        }
    }
    pub fn main() {
        println!("{} {}", E { m: Cm::A }.go(&[4, 5]), E { m: Cm::B }.go(&[4, 5]));
    }
}

mod tuple_into_glob {
    mod g {
        pub struct Un;
    }
    use g::*;
    mod p {
        pub struct Conv<F>(pub F);
        pub trait Parser<I> {
            type Output;
            fn run(&mut self, i: I) -> Self::Output;
            fn into(self) -> Conv<Self>
            where
                Self: Sized,
            {
                Conv(self)
            }
        }
        impl<I: Clone, A: Parser<I>, B: Parser<I>, C: Parser<I>> Parser<I> for (A, B, C) {
            type Output = (A::Output, B::Output, C::Output);
            fn run(&mut self, i: I) -> Self::Output {
                (self.0.run(i.clone()), self.1.run(i.clone()), self.2.run(i))
            }
        }
    }
    #[derive(Clone, Copy)]
    enum Cm {
        A,
        B,
    }
    struct E {
        m: Cm,
    }
    fn a(px: &u8) -> (u8, u8, u8) {
        (*px, 1, 2)
    }
    fn b(px: &u8) -> (u8, u8, u8) {
        (2, 1, *px)
    }
    impl E {
        fn go(&self, buf: &[u8]) -> usize {
            let planes = buf.iter().map(|px| match self.m {
                Cm::A => a(px).into(),
                Cm::B => b(px).into(),
            });
            self.raw(planes)
        }
        fn raw(&self, planes: impl IntoIterator<Item = [u8; 3]>) -> usize {
            planes.into_iter().map(|p| p[0] as usize).sum()
        }
    }
    pub fn main() {
        println!("{} {}", E { m: Cm::A }.go(&[4, 5]), E { m: Cm::B }.go(&[4, 5]));
    }
}

mod struct_into {
    mod p {
        pub struct Conv<F>(pub F);
        pub trait Parser {
            fn into(self) -> Conv<Self>
            where
                Self: Sized,
            {
                Conv(self)
            }
        }
        pub struct S(pub u8);
        impl Parser for S {}
        impl From<S> for u32 {
            fn from(s: S) -> u32 {
                s.0 as u32
            }
        }
        impl Parser for (u8, u8) {}
    }
    mod q {
        use super::p::{Parser, S};
        pub fn go() -> u8 {
            Parser::into(S(4)).0.0 + Parser::into((1u8, 2u8)).0.1
        }
    }
    pub fn main() {
        let x: u32 = p::S(3).into();
        let y: [u8; 2] = (1, 2).into();
        let v: Vec<[u8; 2]> = [(1u8, 2u8)].into_iter().map(|t| t.into()).collect();
        println!("{x} {y:?} {v:?} {}", q::go());
    }
}

fn main() {
    seek_bound::main();
    mul_add::main();
    own_sum::main();
    array_len::main();
    own_borrow::main();
    own_static::main();
    vec_deref::main();
    from_le_bytes::main();
    tuple_into::main();
    tuple_into_glob::main();
    struct_into::main();
}
