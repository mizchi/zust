#![allow(deprecated)]

struct Local;

impl Local {
    fn trim_left(&self) -> u8 {
        7
    }
}

fn main() {
    let version = Some("  ((2026))  ")
        .map(|s| s.trim_right().trim_right_matches(")").trim_left().trim_left_matches('('));
    println!("{:?}", version);

    let owned = String::from("  item!!");
    println!("{}", owned.trim_left().trim_right_matches(|c: char| c == '!'));
    println!("{}", Local.trim_left());
}
