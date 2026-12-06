use std::pin::Pin;
fn escape() -> Pin<&'static mut &'static u32> { std::pin::pin!(&42u32) }
fn main() { println!("{}", **escape()); }
