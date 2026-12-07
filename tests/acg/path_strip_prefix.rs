use std::path::{Path, PathBuf, StripPrefixError};

fn relative<'a>(path: &'a Path, prefix: &Path) -> Result<&'a Path, StripPrefixError> {
    path.strip_prefix(prefix)
}

fn main() {
    let prefix = PathBuf::from("/usr/lib");
    let path = Path::new("/usr//lib/./crate//data/.");
    println!("{}", path.strip_prefix(&prefix).unwrap().display());
    println!("{}", relative(path, Path::new("/usr")).unwrap().display());
    println!("{}", Path::strip_prefix(path, "/").unwrap().display());
    println!("{}", PathBuf::from("./file").strip_prefix(".").unwrap().display());
    println!("{}", Path::new("//.").strip_prefix("").unwrap().display());
    println!("{}", Path::new("abc").strip_prefix("ab").unwrap_err());
    println!("{:?}", "/usr/lib".strip_prefix("/usr"));
}
