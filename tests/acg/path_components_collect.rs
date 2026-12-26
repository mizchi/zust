use std::path::{Path, PathBuf};

fn main() {
    for input in ["/tmp//a/./b", "./a/../b", "name", ""] {
        let path: PathBuf = Path::new(input).components().collect();
        println!("{:?}", path);
    }
    let mut rest = Path::new("base/dir/file").components();
    rest.next();
    let mut output = PathBuf::from("other");
    output.push(rest);
    println!("{:?}", output);
}
