use std::ffi::OsString;
use std::path::PathBuf;

type SearchPath = OsString;

fn append(target: &mut SearchPath, value: PathBuf) {
    target.push(value);
}

fn prefix() -> SearchPath {
    OsString::from("-L")
}

fn main() {
    let mut target = prefix();
    append(&mut target, PathBuf::from("usr"));

    let base = PathBuf::from("bin");
    let mut value = base.as_os_str().to_owned();
    value.push(String::from("/exec"));
    target.push(value);
    target.push("/tool");
    println!("{}", target.to_string_lossy());

    let mut target = String::new();
    let value = 'x';
    target.push(value);
    println!("{target}");
}
