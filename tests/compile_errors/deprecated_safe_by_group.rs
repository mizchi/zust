// #478 review: `#![deny(rust_2024_compatibility)]` denies deprecated_safe_2024: a safe env::set_var before edition 2024
#![deny(rust_2024_compatibility)]
fn main() { std::env::set_var("ZK", "1"); }
