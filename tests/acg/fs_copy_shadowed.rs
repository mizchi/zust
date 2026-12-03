use std::r#fs::{r#copy as copy_standard};

mod fs {
    pub fn copy(_: &str, _: &str) -> u64 {
        17
    }
}

fn main() {
    println!("{}", fs::copy("unused", "unused"));
    println!("{}", copy_standard("bad\0name", "unused").is_err());
    assert!(std::fs::r#copy("bad\0name", "unused").is_err());
    assert!(std::r#fs::copy("bad\0name", "unused").is_err());
}
