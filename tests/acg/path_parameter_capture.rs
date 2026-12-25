use std::path::{Path, PathBuf};

enum ReadError {
    Missing(PathBuf),
}

fn map_error(path: &Path) -> Result<(), ReadError> {
    let read: Result<(), ()> = Err(());
    read.map_err(|_| ReadError::Missing(path.to_owned()))
}

fn map_local_error<P: AsRef<Path> + ?Sized>(path: &P) -> Result<(), ReadError> {
    let path = path.as_ref();
    let read: Result<(), ()> = Err(());
    read.map_err(|_| ReadError::Missing(path.to_owned()))
}

fn nested_local<P: AsRef<Path> + ?Sized>(input: &P) -> (PathBuf, String) {
    let path = input.as_ref();
    let label = "label";
    let run = || {
        let own = || (path.to_owned(), label.to_owned());
        own()
    };
    run()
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
    let ReadError::Missing(local) = map_local_error("local/path").err().unwrap();
    assert_eq!(local.to_str(), Some("local/path"));
    let (owned, text) = nested_local("nested/path");
    assert_eq!(owned.to_str(), Some("nested/path"));
    assert_eq!(text, "label");
    let (owned, text) = nested(path, "label");
    assert_eq!(owned.to_str(), Some("source/config.toml"));
    assert_eq!(text, "label");
    assert_eq!(text_shadow(path), "plain text");
}
