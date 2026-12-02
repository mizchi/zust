// `foo().into()` of an `impl Into<for<'a> fn(&'a ())>` with nothing expected of it (impl-trait/issues/issue-51185):
// the fn pointer into itself, std's reflexive From
fn foo() -> impl Into<for<'a> fn(&'a u8) -> u8> {
    (|x: &u8| *x + 1) as for<'a> fn(&'a u8) -> u8
}
fn bar() -> impl Into<u8> {
    3u8
}
fn main() {
    let f: fn(&u8) -> u8 = |x| *x * 2;
    let g: fn(&u8) -> u8 = f.into();
    let x: u8 = bar().into();
    println!("{} {} {}", g(&4), x, foo().into()(&5));
}
