// A format string's inline capture of a const that two modules define (each renamed apart)
mod a {
    pub const DIR: &str = "/usr/share/zoneinfo";
    pub static COUNT: u32 = 3;
    pub fn path(n: &str) -> String {
        format!("{DIR}/{n} {{DIR}} {COUNT:>4} {DIR:?}")
    }
}
mod b {
    pub const DIR: &str = "/etc";
    pub static COUNT: u32 = 7;
    pub fn path(n: &str) -> String {
        let s = format!("{DIR}/{n}");
        println!("{COUNT}");
        s
    }
}
const DIR: u8 = 1;
fn main() {
    println!("{}", a::path("UTC"));
    println!("{}", b::path("hosts"));
    println!("{DIR}");
    let mut s = String::new();
    use std::fmt::Write;
    write!(s, "[{DIR}]").unwrap();
    println!("{s}");
}
