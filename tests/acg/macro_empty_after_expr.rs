// braced macro calls after an expression's last token: an empty one leaves nothing
macro_rules! g { ($($t:tt)*) => { $($t)* } }
macro_rules! e { ($($t:tt)*) => {} }
macro_rules! r { () => { #[cfg(any())] g!{3} e!{ (x) ; } } }
macro_rules! r2 { () => { e!{ (x) ; } } }
fn f() -> i32 {
    g!{1 + 2} r2!{}
}
fn main() { println!("{}", f()); }
