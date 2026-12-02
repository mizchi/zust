mod fs {
    pub fn copy(_: &str, _: &str) -> u64 {
        17
    }
}

fn main() {
    println!("{}", fs::copy("unused", "unused"));
    println!("{}", std::fs::copy("bad\0name", "unused").is_err());
}
