macro_rules! ty {
    ($t:ty) => { stringify!($t) };
}

macro_rules! path {
    ($p:path) => { stringify!($p) };
}

macro_rules! raw {
    ($($t:tt)*) => { stringify!($($t)*) };
}

fn main() {
    println!("{}", ty!(Vec<Option<u8>>));
    println!("{}", path!(std::collections::HashMap<u8, u16>));
    println!("{}", path!(a::b::<c>));
    println!("{}", ty!((Option <u8>, Vec<Vec<u16> >)));
    println!("{}", ty!(fn(Vec<i32>) -> Option<i32>));
    println!("{}", ty!(<Vec<u8> as IntoIterator>::Item));
    println!("{}", raw!(a < b && b > c));
}
