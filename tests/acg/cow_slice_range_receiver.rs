// A range of a `Cow<[T]>` as a method's receiver: the slice it derefs to (data-encoding's
// `self.0[0 .. 256].try_into().unwrap()`).
use std::borrow::Cow;

struct GenericCow<'a, B: ToOwned + ?Sized>(Cow<'a, B>, Option<Cow<'a, B>>);

fn wrap<'a, B: ToOwned + ?Sized>(value: Cow<'a, B>) -> GenericCow<'a, B> {
    GenericCow(value, None)
}

type Text = str;

struct V(Vec<u8>);
impl V {
    fn sym(&self) -> &[u8; 2] { self.0[0..2].try_into().unwrap() }
}
struct B(Box<[u8]>);
impl B {
    fn sym(&self) -> &[u8; 2] { self.0[1..3].try_into().unwrap() }
}
struct C(Cow<'static, [u8]>);
impl C {
    fn sym(&self) -> &[u8; 2] { self.0[1..3].try_into().unwrap() }
    fn arr(&self) -> [u8; 2] { self.0[..2].try_into().unwrap() }
    fn r(&self) -> Result<&[u8; 9], std::array::TryFromSliceError> { self.0[..].try_into() }
    fn bit(&self) -> usize { (self.0[2] & 0x7) as usize }
}
fn main() {
    let v = V(vec![1, 2, 3]);
    let b = B(vec![1, 2, 3].into_boxed_slice());
    let c = C(Cow::Borrowed(&[7, 8, 9]));
    let s: &[u8] = &[4, 5, 6];
    let a: &[u8; 2] = s[1..].try_into().unwrap();
    println!("{:?} {:?} {:?} {:?} {:?} {} {}", v.sym(), b.sym(), c.sym(), c.arr(), a, c.r().is_err(), c.bit());
    let o = C(Cow::Owned(vec![1, 2, 3, 4]));
    println!("{:?} {:?} {}", o.sym(), o.arr(), o.0.len());
    let w: Cow<'static, [u8]> = Cow::Borrowed(&[7, 8, 9]);
    let n = (&w[1..3]).len();
    let x: [u8; 2] = w[1..3].try_into().unwrap();
    let y: Result<[u8; 2], _> = w[..2].try_into();
    let z: &[u8; 2] = w[1..3].try_into().unwrap();
    println!("{} {:?} {:?} {:?}", n, x, y, z);
    println!("{} {:?} {:?}", w[1..].iter().map(|x| *x as u32).sum::<u32>(), w[1..].to_vec(), w[..1].first());
    let t: Cow<'static, [u16]> = Cow::Owned(vec![300, 400, 500]);
    println!("{:?} {}", &t[1..], t[..2].contains(&400));
    let text = wrap::<Text>(Cow::Borrowed("word"));
    let bytes = wrap::<[u8]>(Cow::Borrowed(&[1, 2, 3]));
    println!("{} {:?}", &text.0[1..], &bytes.0[1..]);
}
