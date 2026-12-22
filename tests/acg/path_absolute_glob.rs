// (a glob import of std::path, and no `kind` or `ErrorKind`: absolute alone brings io::Error's `new` and the current
// directory)
use std::path::*;
fn main() {
    let p = absolute("a/./b").unwrap();
    println!("{} {:?}", p.is_absolute(), p.file_name());
    println!("{:?}", absolute(Path::new("/x//y/.")).unwrap());
    match absolute("") {
        Ok(_) => println!("ok"),
        Err(e) => println!("err: {e}"),
    }
}
