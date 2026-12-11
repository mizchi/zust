use std::path::{Path, PathBuf};

enum ReadError {
    Missing(PathBuf),
}

fn map_error(path: &Path) -> Result<(), ReadError> {
    let read: Result<(), ()> = Err(());
    read.map_err(|_| ReadError::Missing(path.to_owned()))
}

fn nested(path: &Path, label: &str) -> (PathBuf, String) {
    let run = || {
        let own = || (path.to_owned(), label.to_owned());
        own()
    };
    run()
}

fn text_shadow(path: &Path) -> String {
    assert!(!path.as_os_str().is_empty());
    let path: &str = "plain text";
    let own = || path.to_owned();
    own()
}

fn main() {
    let path = Path::new("source/config.toml");
    let result = map_error(path).err().unwrap();
    let ReadError::Missing(missing) = result;
    assert_eq!(missing.to_str(), Some("source/config.toml"));
    let (owned, text) = nested(path, "label");
    assert_eq!(owned.to_str(), Some("source/config.toml"));
    assert_eq!(text, "label");
    assert_eq!(text_shadow(path), "plain text");
}
