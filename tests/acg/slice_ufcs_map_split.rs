// `<[T]>::f(..)` UFCS, `len`/`is_empty` on raw slice pointers,
// `Ref::map_split`/`RefMut::map_split`, and closures returning `split_at`.
use std::cell::{Ref, RefCell, RefMut};
fn split(s: &[u8], mid: usize) -> (&[u8], &[u8]) {
    unsafe { (<[u8]>::get_unchecked(s, ..mid), <[u8]>::get_unchecked(s, mid..)) }
}
fn plen(p: *mut [u8]) -> usize { p.len() }
fn main() {
    let v = [1u8, 2, 3, 4, 5];
    let (a, b) = split(&v, 2);
    println!("{:?} {:?}", a, b);
    let mut w = [0u8; 3];
    println!("{} {}", plen(&mut w[..] as *mut [u8]), (&v[..1] as *const [u8]).is_empty());
    let c = RefCell::new(vec![1u8, 2, 3, 4]);
    {
        let r: Ref<'_, [u8]> = Ref::map(c.borrow(), |v| &v[..]);
        let (x, y) = Ref::map_split(r, |s| s.split_at(1));
        println!("{:?} {:?}", &*x, &*y);
    }
    {
        let r: RefMut<'_, [u8]> = RefMut::map(c.borrow_mut(), |v| &mut v[..]);
        let (mut x, mut y) = RefMut::map_split(r, |s| s.split_at_mut(2));
        x[0] = 10;
        y[1] = 40;
    }
    println!("{:?}", c.borrow());
    sp2();
    ms2();
}

fn sp2() {
    let v = [1u8, 2, 3];
    let s: &[u8] = &v;
    println!("{}", <[u8]>::len(s));
    println!("{:?}", <[u8]>::get(s, 1));
    println!("{:?}", <[u8]>::get(s, ..2));
    println!("{:?}", unsafe { <[u8]>::get_unchecked(s, 1) });
}

fn ap<T: ?Sized, U: ?Sized, V: ?Sized, F: FnOnce(&T) -> (&U, &V)>(t: &T, f: F) -> usize { let (a, b) = f(t); std::mem::size_of_val(a) + 10 * std::mem::size_of_val(b) }
fn ap1<T: ?Sized, U: ?Sized, F: FnOnce(&T) -> (&U, u8)>(t: &T, f: F) -> usize { let (a, _) = f(t); std::mem::size_of_val(a) }
fn ms2() {
    let v = vec![1u8, 2, 3, 4];
    println!("{}", ap1(&v[..], |s| (&s[1..], 0)));
    println!("{}", ap(&v[..], |s| (&s[1..], &s[..1])));
    println!("{}", ap(&v[..], |s| s.split_at(1)));
}
