//! A `ref mut` binding under a `&mut` pattern borrows the field it names: a shared borrow of that field while the
//! binding is used after is E0502 (the pattern takes no reborrow of all of `*p`, its bindings' own loans conflict)
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn call(mut f: impl FnMut(&mut (u8, u8)) -> bool) -> bool {
    let mut t = (1u8, 2u8);
    f(&mut t)
}

fn main() {
    println!("{}", call(|p| {
        let &mut (ref mut a, _) = p;
        let c = &p.0; //~ ERROR
        *a += 1;
        *c == 0
    }));
}
