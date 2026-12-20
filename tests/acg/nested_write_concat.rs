use std::fmt::Write;
macro_rules! csi { ($( $l:expr ),*) => { concat!("x", $( $l ),*) }; }
fn main() {
    let mut s = String::new();
    write!(&mut s, csi!("{};{}H"), 1, 2).unwrap();
    println!("{}", s);
}
