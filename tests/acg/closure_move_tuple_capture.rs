struct D { value: Option<&'static str> }
fn f(r: Result<u8, String>) -> Result<(u8, D), String> { let visitor = D { value: Some("x") }; r.map(|v| (v, visitor)) }
fn g<X>(r: Result<u8, String>, x: X) -> Result<(u8, X), String> { r.map(|v| (v, x)) }
fn main() { println!("{:?}", f(Ok(1)).map(|p| p.1.value)); println!("{:?}", g(Ok(1), String::from("s"))); }
