use std::borrow::Cow;
use std::path::{Path, PathBuf};

fn directory(out_dir: Option<&Path>) -> PathBuf {
    let path = out_dir
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(PathBuf::from("/tmp")));
    path.into_owned()
}

fn directory_from_ref(input: &Option<&Path>) -> PathBuf {
    input
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(PathBuf::from("/tmp")))
        .into_owned()
}

fn text(input: Option<&str>) -> String {
    input
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(String::from("none")))
        .into_owned()
}

fn main() {
    println!(
        "{} {}",
        directory(Some(Path::new("out"))).display(),
        directory(None).display()
    );
    println!(
        "{}",
        directory_from_ref(&Some(Path::new("parent"))).display()
    );
    println!("{} {}", text(Some("given")), text(None));
}
