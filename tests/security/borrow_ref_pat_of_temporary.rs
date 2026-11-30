//! `let &mut (ref mut k, _) = &mut (1, 2);`: the reference is to a temporary the `let` extends, which goes away when
//! the function returns, so returning k is E0515 (a `ref` binding under a `&mut` pattern of a call's result borrows
//! what the result points to instead)
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn first() -> &'static mut u8 {
    let &mut (ref mut k, _) = &mut (1u8, 2u8);
    k //~ ERROR E0515
}

fn main() {
    *first() += 1;
}
