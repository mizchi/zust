// `*dst == *file_dst` of a `&Path` and a PathBuf compares the two paths' places by their components (tar's
// `unpack_in`), and `path.clone_into(&mut buf)` of a `&Path` writes a PathBuf (criterion's `output_directory`)
use std::path::{Path, PathBuf};

fn only_separators(dst: &Path, parts: &[&str]) -> bool {
    let mut file_dst = dst.to_path_buf();
    for part in parts {
        if !part.is_empty() && *part != "." {
            file_dst.push(part);
        }
    }
    *dst == *file_dst
}

struct Config {
    output_directory: PathBuf,
}

impl Config {
    fn output_directory(mut self, path: &Path) -> Config {
        path.clone_into(&mut self.output_directory);
        self
    }
}

fn main() {
    let root = Path::new("/srv/data");
    println!("{} {}", only_separators(root, &["", "."]), only_separators(root, &["a", "b"]));
    let buf = PathBuf::from("/srv//data/");
    println!("{} {}", *root == *buf, *buf != *Path::new("/srv/other"));
    println!("{}", *Path::new("a/b") < *Path::new("a/c"));
    let config = Config { output_directory: PathBuf::from("target/criterion") }.output_directory(Path::new("/tmp/bench"));
    println!("{}", config.output_directory.display());
    let mut text = String::from("a much longer text");
    "short".clone_into(&mut text);
    println!("{text}");
}
