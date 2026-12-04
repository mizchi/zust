#![allow(deprecated)]
use std::{env, fs, io, process};

fn main() {
    let root = env::temp_dir().join(format!("zust-links-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = root.join("source.txt");
    let hard_link = root.join("hard.txt");
    let symlink = root.join("soft.txt");
    fs::write(&source, "original").unwrap();
    fs::hard_link(&source, &hard_link).unwrap();
    fs::soft_link(&source, &symlink).unwrap();

    fs::write(&hard_link, "updated").unwrap();
    assert_eq!(fs::read_to_string(&source).unwrap(), "updated");
    assert_eq!(fs::read_to_string(&symlink).unwrap(), "updated");
    assert_eq!(fs::canonicalize(&symlink).unwrap(), fs::canonicalize(&source).unwrap());

    let invalid = root.join("source.txt\0tail");
    assert_eq!(fs::remove_file(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::hard_link(&invalid, root.join("extra")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::soft_link(&source, &invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::canonicalize(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::read_to_string(&source).unwrap(), "updated");

    fs::remove_dir_all(&root).unwrap();
}
