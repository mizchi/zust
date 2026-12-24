// An impl's associated type that only a binding of its bounds tells (`T` of `I: Iterator<Item = R<T>>`), named in a
// body, in a qualified path and through a bound (pyo3-macros-backend's CombineErrors)
use std::fmt::Debug;
use std::ops::Deref;
type R<T> = Result<T, String>;
trait Combine: Iterator {
    type Ok;
    fn combine(self) -> R<Vec<Self::Ok>>;
}
impl<I, T> Combine for I
where
    I: Iterator<Item = R<T>>,
{
    type Ok = T;
    fn combine(self) -> R<Vec<Self::Ok>> {
        let mut oks: Vec<Self::Ok> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for r in self {
            match r {
                Ok(v) => oks.push(v),
                Err(e) => errors.push(e),
            }
        }
        if errors.is_empty() { Ok(oks) } else { Err(errors.join(", ")) }
    }
}
fn small(x: &mut u8) -> R<u16> {
    if *x > 9 {
        return Err(format!("big {x}"));
    }
    *x += 1;
    Ok(*x as u16)
}
fn unit(v: &mut [u8]) -> R<usize> {
    let mut seen = vec![];
    let _: Vec<()> = v
        .iter_mut()
        .map(|x| {
            small(x)?;
            seen.push(*x);
            Ok(())
        })
        .combine()?;
    Ok(seen.len())
}
fn through<I: Combine>(i: I) -> Option<I::Ok> {
    let mut all: Vec<I::Ok> = i.combine().ok()?;
    all.pop()
}
// (a program's trait, two parameters of one binding, and a binding that gives the parameter another is of)
trait Source {
    type Out;
    fn out(self) -> Self::Out;
}
impl Source for u8 {
    type Out = (String, u8);
    fn out(self) -> (String, u8) {
        (format!("s{self}"), self)
    }
}
trait Split {
    type Left;
    type Both;
    fn split(self) -> (Self::Left, Self::Both);
}
impl<S: Source<Out = (A, B)>, A: Clone, B> Split for S {
    type Left = A;
    type Both = Option<(B, A)>;
    fn split(self) -> (Self::Left, Self::Both) {
        let (a, b) = self.out();
        let left: Self::Left = a.clone();
        let both: Self::Both = Some((b, a));
        (left, both)
    }
}
trait Outs {
    type One;
    fn outs(self) -> Vec<Self::One>;
}
impl<I: Iterator<Item = S>, S: Source<Out = T>, T> Outs for I {
    type One = T;
    fn outs(self) -> Vec<Self::One> {
        let v: Vec<Self::One> = self.map(|s| s.out()).collect();
        v
    }
}
trait Bytes {
    type Elem;
    fn bytes_of(&self) -> usize;
}
impl<P: Deref<Target = [T]>, T> Bytes for P {
    type Elem = T;
    fn bytes_of(&self) -> usize {
        self.len() * std::mem::size_of::<Self::Elem>()
    }
}
// (two traits' of one name: the one the self type alone gives is what its own impl names)
trait Quiet {
    type Kind;
    fn quiet(self) -> usize;
}
impl<I: Iterator<Item = R<T>>, T> Quiet for I {
    type Kind = T;
    fn quiet(self) -> usize {
        self.count()
    }
}
trait Other {
    type Kind;
    fn other(&self) -> Self::Kind;
}
impl<I: Iterator> Other for I {
    type Kind = u128;
    fn other(&self) -> Self::Kind {
        let n: Self::Kind = 9;
        n
    }
}
struct Held<I: Combine>(Vec<I::Ok>);
fn show<T: Debug>(t: T) {
    println!("{t:?}");
}
fn sized<T: Debug>(t: T) {
    println!("{t:?} {}", std::mem::size_of::<T>());
}
fn main() {
    show([1u8, 2].iter_mut().map(small).combine());
    show([1u8, 20, 30].iter_mut().map(|x| small(x)).combine());
    show(unit(&mut [1, 2, 3]));
    show(unit(&mut [1, 20]));
    show(through(vec![Ok::<u8, String>(3)].into_iter()));
    let q: <std::vec::IntoIter<R<char>> as Combine>::Ok = 'q';
    sized(q);
    show(Held::<std::vec::IntoIter<R<u8>>>(vec![4]).0);
    show(7u8.split());
    show(vec![1u8, 2].into_iter().outs());
    show(vec![1u16, 2].bytes_of());
    let i = vec![Ok::<u8, String>(1)].into_iter();
    sized(i.other());
    show(i.quiet());
}
