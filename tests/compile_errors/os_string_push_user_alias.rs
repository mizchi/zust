use std::path::PathBuf;
type OsString = String;
fn main() {
    let mut target: OsString = String::new();
    target.push(PathBuf::from("not-a-char"));
}
