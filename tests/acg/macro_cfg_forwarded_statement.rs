macro_rules! choose {
    (yes) => { choose! { @cfg yes; if true { return 1; } } };
    (no) => { choose! { @cfg no; if true { return 2; } } };
    (@cfg yes; $expr:expr) => { #[cfg(unix)] $expr };
    (@cfg no; $expr:expr) => { #[cfg(windows)] $expr };
}
fn picked() -> u32 {
    choose! { yes }
    41
}
fn fallback() -> u32 {
    choose! { no }
    42
}
macro_rules! expr {
    ($value:expr) => { $value };
}

fn main() {
    println!("{} {} {}", picked(), fallback(), 5 * expr!(if true { 6 } else { 7 }));
}
