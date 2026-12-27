use std::path::PathBuf;
fn main() {
    let mut path = PathBuf::from("map.bin");
    let mut ext = path.extension().unwrap().to_os_string();
    ext.push(".dwp");
    assert!(path.set_extension(ext));
    println!("{}", path.display());
    assert!(path.set_extension(String::from("dbg")));
    println!("{}", path.display());
    assert!(path.set_extension(""));
    println!("{}", path.display());
}
