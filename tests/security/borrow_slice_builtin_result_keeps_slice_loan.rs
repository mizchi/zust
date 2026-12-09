//! A builtin slice method's result of references to the elements (`sl.get(0)` of `&[&[u8]]`): the elements keep
//! the regions stored in the slice, and the reference itself still borrows the slice. Keeping it past the array it
//! borrows is a dangling reference.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn main() {
    let v = vec![1u8];
    let r;
    {
        let a = [&v[..]];
        let sl: &[&[u8]] = &a; //~ ERROR
        r = sl.get(0);
    }
    println!("{:?}", r);
}
