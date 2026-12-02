// Rc / Arc of unsized values spelled with a turbofish or spaces (`Arc::<str>::from`, `Rc <[u8]>`), an `AsRef` bound
// alone, `Arc::into_raw` / `from_raw` of an `Arc<str>`, `Arc::into_inner`, and an over-aligned slice element placed
// at its alignment
use std::rc::Rc;
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
#[repr(align(64))]
struct Big(u8);
fn check<T: AsRef<u32>>(t: T) -> u32 {
    *t.as_ref() + 1
}
fn main() {
    let s = Arc::<str>::from("hello");
    let t: Rc <[u8]> = Rc::from(vec![1u8, 2]);
    println!("{} {:?} {}", s, t, check(Arc::new(7u32)));
    let p = Arc::into_raw(s);
    let b = unsafe { Arc::from_raw(p) };
    println!("{} {}", b, Arc::strong_count(&b));
    let c = Arc::new(String::from("x"));
    let d = c.clone();
    println!("{:?} {:?}", Arc::into_inner(c), Arc::into_inner(d));
    let v: Rc<[Big]> = Rc::from(vec![Big(1), Big(2), Big(3)]);
    let ok = v.iter().all(|b| (b as *const Big as usize) % 64 == 0);
    println!("{} {:?}", ok, v[2]);
}
