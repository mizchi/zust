#![allow(non_upper_case_globals)]
const state: usize = 1;

fn map(f: impl FnOnce(usize) -> usize) -> usize {
    f(2)
}

fn run(value: usize) -> usize {
    match value {
        0 => map(|x| x + state),
        state => 4,
        _ => 5,
    }
}

fn main() {
    println!("{} {} {}", run(0), run(1), run(2));
}
