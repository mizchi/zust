use std::env::*;

// `ArgsOs` by its name, as a glob import of std::env gives it.
fn count_os(args: ArgsOs) -> usize {
    args.count()
}

fn first_os(mut args: ArgsOs) -> bool {
    args.next().is_some()
}

fn main() {
    println!("{}", count_os(std::env::args_os()) == std::env::args().count());
    println!("{}", first_os(std::env::args_os()));
    let named: std::env::ArgsOs = std::env::args_os();
    println!("{}", named.len() >= 1);
}
