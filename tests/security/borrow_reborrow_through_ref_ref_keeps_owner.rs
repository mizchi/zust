//! A reborrow of a field through a `&&T` local lives as long as what `*s` points to: where that is a local the
//! function owns (`let r = &o; let s = &r;`), returning it is a dangling reference to o.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct Seg { arguments: Vec<u8> }
fn f() -> &'static Vec<u8> {
    let o = Seg { arguments: vec![1] };
    let r = &o;
    let s = &r;
    let a = &s.arguments;
    a //~ ERROR
}
fn main() {
    println!("{}", f().len());
}
