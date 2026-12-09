// `i64::from(x)` beside a trait of the program's with a `from` for the number (num-traits' `impl NumCast for i64 {
// fn from<N: ToPrimitive>(n: N) -> Option<i64> }`, out of scope where the call is) and std's `impl From<NonZero<i64>>
// for i64` (the prelude's, as the program names NonZero): std's From, as rustc takes it; with an argument that is no
// plain local too (a call, a block), whose type the inference does not know first. Before, chrono's
// `1 + i64::from(try_consume!(scan::short_month0(s)))` took NumCast's from, an Option ("expected `i32`, found `i64`").
// A `no_implicit_prelude` that marks no module (in an array, in a macro's unexpanded token tree) keeps std's From too
mod cast {
    pub trait ToPrimitive {
        fn to_i64(&self) -> Option<i64>;
    }
    impl ToPrimitive for u8 {
        fn to_i64(&self) -> Option<i64> { Some(*self as i64 + 1000) }
    }
    impl ToPrimitive for i32 {
        fn to_i64(&self) -> Option<i64> { Some(*self as i64 + 1000) }
    }
    pub trait NumCast: Sized {
        fn from<N: ToPrimitive>(n: N) -> Option<Self>;
    }
    impl NumCast for i64 {
        fn from<N: ToPrimitive>(n: N) -> Option<i64> { n.to_i64() }
    }
    impl NumCast for i32 {
        fn from<N: ToPrimitive>(n: N) -> Option<i32> { n.to_i64().map(|v| v as i32) }
    }
    pub fn via_numcast() -> Option<i64> { <i64 as NumCast>::from(7u8) }
}
use std::num::NonZero;
#[allow(unused_macros)]
macro_rules! without_prelude {
    () => {
        #[no_implicit_prelude]
        mod bare {}
    };
}

fn month0(s: &str) -> Result<(&str, u8), ()> {
    if s.len() < 3 { Err(()) } else { Ok((&s[3..], if &s[..3] == "Feb" { 1 } else { 0 })) }
}
fn offset() -> i32 { -3600 }
fn parse(mut s: &str) -> Result<(i64, &str), ()> {
    macro_rules! try_consume {
        ($e:expr) => {{
            let (s_, v) = $e?;
            s = s_;
            v
        }};
    }
    let month = 1 + i64::from(try_consume!(month0(s)));
    Ok((month, s))
}
fn main() {
    let no_implicit_prelude = 0;
    let _ = [no_implicit_prelude];
    println!("{:?}", parse("Feb rest"));
    let wide = i64::from(offset()) * 2;
    println!("{wide}");
    let nz = NonZero::new(5i64).unwrap();
    println!("{}", i64::from(nz) + 1);
    let small: i32 = i32::from(offset() as i16);
    println!("{small}");
    println!("{:?}", cast::via_numcast());
}
