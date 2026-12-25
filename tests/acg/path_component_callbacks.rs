use std::path::{Path, PathBuf};

fn rest(path: Option<&Path>, base: &Path) -> Option<PathBuf> {
    path.and_then(|path| {
        let rest = path.strip_prefix(base).ok()?;
        Some(rest.to_path_buf())
    })
}

fn main() {
    let mut paths = vec![PathBuf::from("/ab"), PathBuf::from("/a/c")];
    println!(
        "{}",
        paths.iter().filter(|path| path.starts_with("/a")).count()
    );
    println!("{} {}", paths[0].starts_with("/a"), paths[0].ends_with("b"));
    paths.sort_unstable();
    println!("{paths:?}");

    let tail = |path: &Path| path.strip_prefix("/a").unwrap().to_path_buf();
    println!("{:?}", tail(Path::new("/a/b")));
    println!("{:?}", rest(Some(Path::new("/a/b")), Path::new("/a")));

    let same = |a: &Path, b: &Path| a == b;
    let text = |a: &str, b: &str| a == b;
    println!(
        "{} {}",
        same(Path::new("/a//b/"), Path::new("/a/b")),
        text("/a//b/", "/a/b")
    );
    let mut two = vec![Path::new("a/b"), Path::new("a-b")];
    two.sort();
    println!("{two:?}");
    let mut two = vec!["a/b", "a-b"];
    two.sort();
    println!("{two:?}");
}
