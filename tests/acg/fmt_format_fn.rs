// `std::fmt::format(args)` and `fmt::format` through `use std::fmt` (#254, anyhow's `format_err`)
use std::fmt::{self, Arguments};
fn msg(args: Arguments) -> String { match args.as_str() { Some(s) => s.to_string(), None => fmt::format(args) } }
fn main() { println!("{}|{}", msg(format_args!("a {}", 1)), std::fmt::format(format_args!("{:>3}", 7))); }
