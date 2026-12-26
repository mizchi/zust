// std::path::is_separator, imported, by its whole path and as a fn value (globset's `!is_separator('\\')`: "cannot
// find value `is_separator`" before)
use std::path::is_separator;

fn main() {
    println!("{} {} {}", is_separator('/'), !is_separator('\\'), std::path::is_separator('x'));
    let seps: Vec<bool> = "a/b.c".chars().map(is_separator).collect();
    println!("{:?} {:?}", seps, Some('a').map_or(true, is_separator));
}
