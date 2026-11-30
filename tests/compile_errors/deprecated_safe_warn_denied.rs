// #478 review: `#![warn(deprecated_safe_2024)]` under `#![deny(warnings)]` is denied: a safe env::set_var before
// edition 2024
#![deny(warnings)]
#![warn(deprecated_safe_2024)]
fn main() { std::env::set_var("ZK", "1"); }
