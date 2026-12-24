use std::path::Path;

fn compare(a: &Path, b: &Path) {
    println!("{} {} {} {} {} {}", a == b, a != b, a < b, a <= b, a > b, a >= b);
    println!("{} {}", a.starts_with(b), a.ends_with(b));
}

fn main() {
    for (left, right) in [
        ("/ab", "/a"), ("/ab", "b"), ("/a//b/", "/a/b"), ("a-b", "a/b"),
        ("a/./b", "a/b"), ("./a", "a"), ("", "."), ("../a", "./a"),
        ("/a/b", "a/b"), ("a/b", "/a/b"), ("a", "a//"), ("a/b", ""),
        ("a//../b/", "../b"), ("a/β/γ", "γ"), ("/", "///"), ("a/b", "a"),
    ] {
        compare(Path::new(left), Path::new(right));
    }

    let path = Some(Path::new("/a/b"));
    if let Some(p) = path {
        println!("{:?}", p.strip_prefix("/a"));
    }
    println!("{:?}", path.map(|p| p.strip_prefix("/a").unwrap()));
    println!("{:?}", path.map(|p| p.starts_with("/a/") && !p.ends_with("a/bb")));
    let text = Some("/a/b");
    println!("{:?}", text.map(|p| p.strip_prefix("/a").unwrap()));
    assert!("/ab".starts_with("/a"));
    assert!("/ab".ends_with("b"));
    assert!("/a//b/" != "/a/b");
}
