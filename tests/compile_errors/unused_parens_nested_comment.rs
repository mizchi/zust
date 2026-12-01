#![deny(unused_parens)]
fn main() {
    let mut x = 0;
    let _ = ( /* outer /* ) */ ( */ & /* nested /* inner */ */ mut x );
}
