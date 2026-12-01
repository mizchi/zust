#![deny(unused_parens)]
fn main() {
    'outer: loop { let _ = (continue /* to the next iteration */ 'outer); }
}
