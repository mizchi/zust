// (#464 review) `mod  r#ref` / `mod /* c */ r#foo`: any whitespace or comment between `mod` and the raw name
mod  r#ref {
    pub fn f() -> i32 { 3 }
}
mod /* c */ r#foo {
    pub fn g() -> i32 { 4 }
}
fn main() {
    println!("{} {}", r#ref::f(), foo::g());
}
