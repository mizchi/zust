use std::borrow::Cow;
use std::path::{Path, PathBuf};

struct Probe<'a> {
    dir: Cow<'a, Path>,
}

fn probe(dir: PathBuf) -> Probe<'static> {
    Probe { dir: Cow::Owned(dir) }
}

fn borrowed(path: &Path) -> Cow<'_, Path> {
    Cow::Borrowed(path)
}

fn main() {
    let owned: PathBuf = probe(PathBuf::from("owned")).dir.into_owned();
    let copy: PathBuf = borrowed(Path::new("borrowed")).into_owned();
    let text: Cow<'_, str> = Cow::Owned(String::from("text"));
    println!("{:?} {:?} {}", owned, copy, text.into_owned());

    let path = Path::new("reference");
    let reference: Cow<'_, &Path> = Cow::Borrowed(&path);
    println!("{:?}", reference.into_owned());
}
