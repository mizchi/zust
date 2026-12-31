// std's conversions between its own types, by `x.into()`, by `X::from(x)` and by the bound of a type parameter:
// each is the same value, moved or copied as std does it.
use std::borrow::Cow;
use std::collections::BinaryHeap;
use std::ffi::CString;
use std::fmt::Debug;
use std::num::{NonZeroU16, NonZeroU8, NonZeroI64};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

fn into<T: Into<U>, U: Debug>(t: T) -> U { t.into() }
fn from<T, U: From<T> + Debug>(t: T) -> U { U::from(t) }

struct Named { name: Arc<str>, bytes: Rc<[u8]>, pair: (u8, u8) }
impl Named {
    fn new(name: impl Into<Arc<str>>, bytes: impl Into<Rc<[u8]>>, pair: impl Into<(u8, u8)>) -> Named {
        Named { name: name.into(), bytes: bytes.into(), pair: pair.into() }
    }
}

struct Loud(u8);
impl Drop for Loud {
    fn drop(&mut self) { println!("drop {}", self.0); }
}

fn main() {
    // (the texts)
    let cow: Cow<str> = Cow::Borrowed("ab");
    let a: Arc<str> = Arc::from(cow.clone());
    let b: Box<str> = Box::from(cow.clone());
    let c: Rc<str> = cow.into();
    println!("{a} {b} {c}");
    let boxed = String::from("cd").into_boxed_str();
    let bytes: Box<[u8]> = <Box<[u8]>>::from(boxed.clone());
    let again: Box<[u8]> = boxed.clone().into();
    let shared: Rc<str> = Rc::from(boxed);
    let as_bytes: Rc<[u8]> = Rc::from(shared.clone());
    println!("{bytes:?} {again:?} {shared} {as_bytes:?}");
    // (the lists)
    let list: Cow<[u16]> = Cow::Owned(Vec::from([1, 2]));
    let d: Rc<[u16]> = Rc::from(list.clone());
    let e: Box<[u16]> = list.clone().into();
    let f: Arc<[u16]> = from(list);
    println!("{d:?} {e:?} {f:?}");
    let heap = BinaryHeap::from(Vec::from([1u8, 3, 2]));
    let mut items = Vec::from(heap.clone());
    items.sort();
    let mut more: Vec<u8> = into(heap);
    more.sort();
    println!("{items:?} {more:?}");
    let text: Vec<u8> = CString::new("ef").unwrap().into();
    println!("{text:?}");
    // (the numbers)
    let n = NonZeroU8::new(7).unwrap();
    let wide: NonZeroU16 = n.into();
    let wider = NonZeroI64::from(n);
    println!("{wide} {wider} {:?}", from::<_, NonZeroU16>(n));
    // (an array and a tuple of its length)
    let [r, g, b]: [u8; 3] = (1, 2, 3).into();
    let (x, y): (u8, u8) = [4, 5].into();
    println!("{r}{g}{b} {x}{y} {:?} {:?}", into::<_, [i64; 2]>((6, 7)), from::<_, (char, char)>(['a', 'b']));
    let (first, second): (Loud, Loud) = [Loud(1), Loud(2)].into();
    drop(second);
    let back: [Loud; 2] = (first, Loud(3)).into();
    println!("{}", back.len());
    // (a path, shared)
    let path = PathBuf::from("a/b");
    let p: Arc<Path> = Arc::from(path.clone());
    let q = Rc::<Path>::from(path.clone());
    println!("{} {} {:?}", p.display(), q.components().count(), from::<_, Arc<Path>>(path));
    // (what a parameter's bound takes)
    let named = Named::new(Cow::Borrowed("gh"), Vec::from([9u8]).into_boxed_slice(), [1, 2]);
    println!("{} {:?} {:?}", named.name, named.bytes, named.pair);
}
