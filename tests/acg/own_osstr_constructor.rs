struct OsStr(u8);

impl OsStr {
    fn new(n: u8) -> Self {
        Self(n)
    }
}

fn main() {
    println!("{}", OsStr::new(7).0);
    println!("{}", std::ffi::OsStr::new("std").as_encoded_bytes().len());
}
