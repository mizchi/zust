include!("consts.rs");

mod std {
    macro_rules! line { () => { 123u32 } }
    pub(crate) use line;
}

fn main() {
    println!("{} {}", A, std::line!());
}
