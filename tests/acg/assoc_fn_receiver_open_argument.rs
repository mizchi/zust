// A generic type's associated fn as a method's receiver, a type argument of it left open (syn's
// `Punctuated::<_, Comma>::parse_terminated.parse2(tokens)`): the uses of the result decide it
use std::marker::PhantomData;
type Stream<'a> = &'a Buf; struct Buf(Vec<i64>); type Result<T> = std::result::Result<T, String>;
trait Parse: Sized { fn parse(b: Stream) -> Result<Self>; }
#[derive(Debug, Clone, PartialEq)] struct Meta(i64); impl Parse for Meta { fn parse(b: Stream) -> Result<Self> { Ok(Meta(b.0[0])) } }
#[derive(Debug, Clone, PartialEq)] struct Lit(i64); impl Parse for Lit { fn parse(b: Stream) -> Result<Self> { Ok(Lit(b.0[0] * 100)) } }
struct Comma;
struct Punct<T, P> { v: Vec<T>, p: PhantomData<P> }
impl<T, P> Punct<T, P> { fn parse_terminated(b: Stream) -> Result<Self> where T: Parse { let mut v = vec![]; for i in &b.0 { v.push(T::parse(&Buf(vec![*i]))?); } if v.len() > 3 { return Err("long".into()); } Ok(Punct { v, p: PhantomData }) } }
impl<T, P> IntoIterator for Punct<T, P> { type Item = T; type IntoIter = std::vec::IntoIter<T>; fn into_iter(self) -> Self::IntoIter { self.v.into_iter() } }
trait Parser: Sized { type Output; fn parse2(self, t: Vec<i64>) -> Result<Self::Output>; }
impl<F, T> Parser for F where F: FnOnce(Stream) -> Result<T> { type Output = T; fn parse2(self, t: Vec<i64>) -> Result<T> { self(&Buf(t)) } }
trait Arg: Default { fn argument(&mut self, n: &str, m: Meta) -> std::result::Result<(), Vec<String>>; }
#[derive(Default, Debug)] struct A(Vec<Meta>);
impl Arg for A { fn argument(&mut self, _n: &str, m: Meta) -> std::result::Result<(), Vec<String>> { if m.0 < 0 { return Err(vec![format!("{m:?}")]); } self.0.push(m); Ok(()) } }
fn take(m: Meta) -> i64 { m.0 }
fn p1<T: Arg>(t: Vec<i64>) -> (T, Vec<String>) { let mut result = T::default(); let mut errors = Vec::new(); let r = Punct::<_, Comma>::parse_terminated.parse2(t); match r { Ok(meta) => { for a in meta { if let Err(e) = result.argument("x", a) { errors.extend(e); } } } Err(e) => errors.push(e) } (result, errors) }
fn p2<T: Arg>(t: Vec<i64>) -> i64 { let r = Punct::<_, Comma>::parse_terminated.parse2(t); let mut s = 0; match r { Ok(meta) => for a in meta { s += take(a); }, Err(_) => s = -1 } s }
fn p3<T: Arg>(t: Vec<i64>) -> (T, Vec<String>) { let mut result = T::default(); let mut errors = Vec::new(); let r = Punct::<_, Comma>::parse_terminated.parse2(t); if let Ok(meta) = r { for a in meta { if let Err(e) = result.argument("x", a) { errors.extend(e); } } } (result, errors) }
fn p4<T: Arg>(t: Vec<i64>) -> A { let mut result = A::default(); let r = Punct::<_, Comma>::parse_terminated.parse2(t); if let Ok(meta) = r { for a in meta { result.0.push(a); } } result }
fn p7<T: Arg>(t: Vec<i64>) -> Result<Punct<Lit, Comma>> { Punct::parse_terminated.parse2(t) } impl<T: std::fmt::Debug, P> std::fmt::Debug for Punct<T, P> { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { self.v.fmt(f) } }
fn p8<T: Arg>(t: Vec<i64>) -> Result<i64> { let r: Punct<Lit, Comma> = Punct::parse_terminated.parse2(t)?; Ok(r.v[0].0) }
impl<T: Parse, P> Punct<T, P> { fn both(t: Vec<i64>) -> Result<Vec<T>> { Ok(Self::parse_terminated.parse2(t)?.v) } fn full(t: Vec<i64>) -> Result<Vec<T>> { Ok(Punct::<T, P>::parse_terminated.parse2(t)?.v) } } fn q1<T: Arg>(t: Vec<i64>) -> (Result<Vec<Lit>>, Result<Vec<Meta>>) { (Punct::<_, Comma>::both(t.clone()), Punct::<_, u8>::full(t)) }
fn q2<T: Arg>(t: Vec<i64>) -> Result<Vec<Lit>> { let m = Punct::<Lit, Comma>::parse_terminated.parse2(t)?; Ok(m.into_iter().collect()) }
fn q3<T: Arg>(t: Vec<i64>) -> Result<i64> { fn tk(p: Punct<Meta, Comma>) -> i64 { p.v.len() as i64 } let m = <Punct<_, Comma>>::parse_terminated.parse2(t.clone())?; Ok(tk(m) + tk((Punct::<_, _>::parse_terminated).parse2(t)?)) }
fn q4<T: Arg>(t: Vec<i64>) -> Result<Vec<i64>> { let m = Punct::<_, Comma>::parse_terminated.parse2(t)?; let mut o = vec![]; for Meta(x) in m { o.push(x) } Ok(o) }
fn q5<T: Arg>(t: Vec<i64>) -> Result<i64> { Punct::<_, Comma>::parse_terminated.parse2(t).map(|m| m.into_iter().map(|m: Meta| m.0).sum()) }
struct W<T>(Vec<T>); impl<T: Parse> W<(T, T)> { fn pair(b: Stream) -> Result<Self> { Ok(W(vec![(T::parse(b)?, T::parse(b)?)])) } } fn q6<T: Arg>(t: Vec<i64>) -> Result<i64> { let w = W::<(_, Meta)>::pair.parse2(t)?; let (a, b) = &w.0[0]; Ok(take(a.clone()) + take(b.clone())) }
fn main() {
    println!("p1 {:?} {:?}", p1::<A>(vec![1, -2, 3]), p1::<A>(vec![1, 2, 3, 4]));
    println!("p2 {:?} {:?}", p2::<A>(vec![1, -2, 3]), p2::<A>(vec![1, 2, 3, 4]));
    println!("p3 {:?} {:?}", p3::<A>(vec![1, -2, 3]), p3::<A>(vec![1, 2, 3, 4]));
    println!("p4 {:?} {:?}", p4::<A>(vec![1, -2, 3]), p4::<A>(vec![1, 2, 3, 4]));
    println!("p7 {:?} {:?}", p7::<A>(vec![1, -2, 3]), p7::<A>(vec![1, 2, 3, 4]));
    println!("p8 {:?} {:?}", p8::<A>(vec![1, -2, 3]), p8::<A>(vec![1, 2, 3, 4]));
    println!("q1 {:?} {:?}", q1::<A>(vec![1, -2, 3]), q1::<A>(vec![1, 2, 3, 4]));
    println!("q2 {:?} {:?}", q2::<A>(vec![1, -2, 3]), q2::<A>(vec![1, 2, 3, 4]));
    println!("q3 {:?} {:?}", q3::<A>(vec![1, -2, 3]), q3::<A>(vec![1, 2, 3, 4]));
    println!("q4 {:?} {:?}", q4::<A>(vec![1, -2, 3]), q4::<A>(vec![1, 2, 3, 4]));
    println!("q5 {:?} {:?}", q5::<A>(vec![1, -2, 3]), q5::<A>(vec![1, 2, 3, 4]));
    println!("q6 {:?} {:?}", q6::<A>(vec![1, -2, 3]), q6::<A>(vec![1, 2, 3, 4]));
}
