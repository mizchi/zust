use std::borrow::Cow;
use std::path::{Path, PathBuf};

fn label(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn main() {
    let borrowed: Cow<'_, Path> = Cow::Borrowed(Path::new("borrowed"));
    let owned: Cow<'_, Path> = Cow::Owned(PathBuf::from("owned"));
    println!("{} {}", label(&borrowed), label(&owned));
}
