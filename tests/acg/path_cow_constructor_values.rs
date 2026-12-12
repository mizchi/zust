use std::borrow::Cow;
use std::path::{Path, PathBuf};

fn which(path: &Path) -> Option<PathBuf> {
    Some(path.to_owned())
}

fn choose(clang: bool) -> PathBuf {
    let fallback = Cow::Borrowed(Path::new("cc"));
    let default = if clang {
        which(Path::new("clang"))
            .map(Cow::Owned)
            .unwrap_or(fallback)
    } else {
        fallback
    };
    default.into_owned()
}

fn choose_text(mapped: bool) -> String {
    let fallback = Cow::Borrowed("shell");
    Some(String::from("command")).filter(|_| mapped).map(Cow::Owned).unwrap_or(fallback).into_owned()
}

fn main() {
    println!("{} {}", choose(false).display(), choose(true).display());
    println!("{} {}", choose_text(false), choose_text(true));
}
