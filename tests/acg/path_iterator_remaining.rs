use std::path::{self, Components, Iter, Path};

trait Remaining {
    fn remaining(&self) -> &Path;
}

impl Remaining for Components<'_> {
    fn remaining(&self) -> &Path {
        self.as_path()
    }
}

impl Remaining for Iter<'_> {
    fn remaining(&self) -> &Path {
        self.as_path()
    }
}

fn components(path: &Path) -> std::path::Iter<'_> {
    path.iter()
}

fn first(path: &Path) -> path::Iter<'_> {
    path.iter()
}

fn main() {
    let (path, _) = (Path::new("///./tmp//ü/bar/.//"), ());
    assert!(path::is_separator('/'));
    let mut iter = components(path);
    println!("{}", iter.remaining().display());
    iter.next();
    iter.next_back();
    println!("{}", iter.remaining().display());

    let path = Path::new(".//foo/./bar//.");
    let mut components = path.components();
    components.next_back();
    println!("{}", components.remaining().display());
    let mut iter = first(path);
    iter.next_back();
    iter.next_back();
    println!("{}", iter.remaining().display());
    iter.next();
    println!("{}", iter.remaining().as_os_str().is_empty());

    let values = [7u8];
    let mut slice: std::slice::Iter<'_, u8> = values.iter();
    println!("{}", *slice.next().unwrap());
}
