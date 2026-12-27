use std::ffi::OsString;
use std::path::PathBuf;
type Name = OsString;

struct FilePath(OsString);

impl From<OsString> for FilePath {
    fn from(name: OsString) -> Self {
        FilePath(name)
    }
}

impl From<PathBuf> for FilePath {
    fn from(path: PathBuf) -> Self {
        FilePath::from(OsString::from(path))
    }
}

fn main() {
    let file = FilePath::from(PathBuf::from("dir/name"));
    let alias = Name::from(PathBuf::from("alias"));
    let paths = vec![PathBuf::from("one"), PathBuf::from("two")];
    let names: Vec<_> = paths.into_iter().map(OsString::from).collect();
    println!("{:?} {:?} {:?}", file.0, alias, names);
}
