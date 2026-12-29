use std::marker::PhantomData;
struct Parser<I, E>(PhantomData<(I, E)>);
impl<I, E> Parser<I, E> {
    fn parse(v: i32) -> i32 {
        v + 1
    }
}
fn apply(f: fn(i32) -> i32, v: i32) -> i32 {
    f(v)
}

macro_rules! parse_with {
    ($parser:path, $input:expr) => {
        apply($parser, $input)
    };
}
macro_rules! forward {
    ($parser:path) => {
        parse_with!($parser, 11)
    };
}
macro_rules! spelling {
    ($p:path) => {
        stringify!($p)
    };
}
fn main() {
    let a = parse_with!(Parser < i32, u8 > ::parse, 6);
    let b = forward!(Parser<Option<i32>, (u32, u8)>::parse);
    let c = parse_with!(Parser::<i32, ()>::parse, 4);
    println!("{a} {b} {c}");
    println!("{}", spelling!(Parser < i32, u8 > ::parse));
}
