const A: u8 = 255;
mod nested {
    #[allow(non_snake_case)]
    const fn pick(A: u8) -> u8 { [A + 1, A][1] }
    pub const VALUE: u8 = pick(1);
}
fn main() {
    assert_eq!(A, 255);
    assert_eq!(nested::VALUE, 1);
}
