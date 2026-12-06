#![allow(unused_parens)]

struct Pair(&'static u32, &'static u32);
static FIRST: Pair = ({
    static VALUE: u32 = 31;
    Pair(&VALUE, &VALUE)
});
static SECOND: Pair = (({
    static VALUE: u32 = 32;
    Pair(&VALUE, &VALUE)
}));
fn main() {
    println!("{} {} {} {}", FIRST.0, SECOND.0, std::ptr::eq(FIRST.0, FIRST.1), std::ptr::eq(FIRST.0, SECOND.0));
}
