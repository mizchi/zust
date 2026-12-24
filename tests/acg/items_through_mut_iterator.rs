// What an iterator reached through a `&mut` yields holds what the iterator borrows, not the `&mut`: returned from a
// function that owns the iterator, and from an `FnMut` closure that captures it by reference.
use std::slice::IterMut;

#[derive(Debug, PartialEq)]
struct A(u8);

type Item<'a> = Option<&'a mut A>;

fn by_ref_next<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); it.by_ref().next() }
fn named_next<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let r = &mut it; r.next() }
fn written_next<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); (&mut it).next() }
fn reborrowed<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let r = &mut it; let q = &mut *r; q.next() }
fn next_back<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let r = it.by_ref(); return r.next_back(); }
fn find<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); it.by_ref().find(|x| x.0 > 1) }
fn nth<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let r = it.by_ref(); r.nth(1) }
fn last<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let r = it.by_ref(); r.last() }
fn max<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); it.by_ref().max_by_key(|x| x.0) }
fn adapted<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); let mut g = it.by_ref().skip(1); g.next() }
fn filtered<'a>(v: &'a mut [A]) -> &'a mut A { let mut it = v.iter_mut(); it.by_ref().filter(|x| x.0 > 1).next().unwrap() }
fn looped<'a>(v: &'a mut [A]) -> Item<'a> { let mut it = v.iter_mut(); for x in it.by_ref() { if x.0 > 1 { return Some(x); } } None }
fn while_let<'a>(v: &'a mut [A]) -> Item<'a> {
    let mut it = v.iter_mut();
    let r = &mut it;
    while let Some(x) = r.next() { if x.0 > 1 { return Some(x); } }
    None
}

struct S<'a> { it: IterMut<'a, A> }
impl<'a> S<'a> {
    fn second(&mut self) -> Item<'a> { let mut f = || self.it.by_ref().next(); f(); f() }
}

fn main() {
    let fns: [for<'a> fn(&'a mut [A]) -> Item<'a>; 12] =
        [by_ref_next, named_next, written_next, reborrowed, next_back, find, nth, last, max, adapted, looped, while_let];
    for f in fns {
        let mut v = [A(1), A(2), A(3)];
        f(&mut v).unwrap().0 += 10;
        println!("{v:?}");
    }
    let mut v = vec![A(1), A(2), A(3)];
    filtered(&mut v).0 += 10;
    S { it: v.iter_mut() }.second().unwrap().0 += 1;
    println!("{v:?}");

    let mut v = vec![A(1), A(2), A(3), A(4), A(5), A(6)];
    {
        let mut it = v.iter_mut();
        let mut at_least = |n: u8| {
            for x in &mut it {
                if x.0 < n { continue; }
                return Ok(x);
            }
            Err(n)
        };
        let (a, b) = (at_least(1).unwrap(), at_least(3).unwrap());
        a.0 += 10;
        b.0 += 20;
        println!("{a:?} {b:?}");
    }
    println!("{v:?}");
    {
        // (a closure passed to a call: `it` is free again after it, while the items live)
        let mut it = v.iter_mut();
        let two: Vec<_> = (0..2).map_while(|_| it.by_ref().next()).collect();
        let odd = Some(1).and_then(|n| it.find(|x| x.0 % 2 == n));
        let next = it.next();
        println!("{two:?} {odd:?} {next:?}");
    }
    println!("{v:?}");
}
