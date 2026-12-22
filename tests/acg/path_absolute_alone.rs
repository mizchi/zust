// `std::path::absolute` in a program that names nothing else of std::env or io::Error: its body's current
// directory (for a relative path) and io::Error's `new` (for an empty one) come with it all the same
use std::path::{absolute, Path};

fn main() {
    let p = std::path::absolute("a/./b").unwrap();
    println!("{} {}", p.is_absolute(), p.file_name().unwrap().to_str().unwrap());
    println!("{:?}", absolute(Path::new("/x//y/.")).unwrap());
    println!("{:?}", absolute("").map_err(|e| e.kind()));
}
