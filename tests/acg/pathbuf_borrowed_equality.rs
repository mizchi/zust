use std::path::{Path, PathBuf};

fn nonempty(path: impl Into<PathBuf>) -> bool {
    let path = path.into();
    path != Path::new("")
}

fn to_owned<P: AsRef<Path>, S: AsRef<str>>(path: P, text: S) -> (PathBuf, String) {
    (path.as_ref().to_owned(), text.as_ref().to_owned())
}

fn main() {
    let owned = PathBuf::from("/tmp/file");
    let borrowed = Path::new("/tmp/file");
    assert!(owned == borrowed);
    assert!(borrowed == owned);
    assert!(owned != Path::new("/tmp/other"));
    assert!(Path::new("/tmp/other") != owned);
    assert!(nonempty("relative"));
    assert!(!nonempty(""));
    let (path, text) = to_owned("/tmp/file", "file");
    assert!(path == borrowed);
    assert_eq!(text, "file");
    println!("{}", owned.display());
}
