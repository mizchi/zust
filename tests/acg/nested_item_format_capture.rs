// A format string's capture of a const written in a fn's body, where another fn has one of its name
fn a() -> String {
    const NAME: &str = "left";
    static WIDTH: usize = 6;
    let s = 3;
    let n: usize = "7".parse().unwrap_or_else(|e: std::num::ParseIntError| panic!("\"{NAME}\" must be usize, error: {e}, value: {s}"));
    assert!(n > 0, "\"{NAME}\" cannot be set to 0");
    format!("{NAME} {n} {{NAME}} {NAME:>WIDTH$}|{0}", "{NAME}")
}
fn b() -> String {
    const NAME: &str = "right";
    static WIDTH: usize = 8;
    let inner = {
        const NAME: u8 = 9;
        format!("{NAME:02}")
    };
    format!("{NAME:>8} {inner} {:>WIDTH$}", 1)
}
fn c() -> String {
    const NAME: &str = "item";
    #[allow(non_snake_case)]
    let Name = 5;
    format!("{NAME} {Name}")
}
fn main() {
    println!("{} | {} | {}", a(), b(), c());
}
