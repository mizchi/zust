use std::path::{Path, PathBuf, StripPrefixError};

fn relative(file: &Path, source_root: Option<&Path>) -> Option<PathBuf> {
    source_root.and_then(|root| {
        let rel = file.parent()?.strip_prefix(root).ok()?;
        Some(rel.to_owned())
    })
}

fn with_result(file: &Path, root: &Path) -> Result<PathBuf, StripPrefixError> {
    Ok(file.strip_prefix(root)?.to_owned())
}

fn parent(file: &Path) -> Option<&Path> {
    file.parent()
}

fn from_parent(file: &Path) -> Option<PathBuf> {
    let path = parent(file)?;
    Some(path.to_owned())
}

fn main() {
    let file = Path::new("/work/src/main.c");
    let root = Path::new("/work");
    println!("{}", relative(file, Some(root)).unwrap().display());
    println!("{}", with_result(file, root).unwrap().display());
    println!("{}", from_parent(file).unwrap().display());

    let text = "name=value".strip_prefix("name=").unwrap().to_owned();
    println!("{text}");
}
