use std::path::{Path, PathBuf};
struct Sources;
impl Sources {
    fn paths(&self) -> impl Iterator<Item = &Path> {
        ["a", "b"].into_iter().map(Path::new)
    }
    fn strs(&self) -> impl Iterator<Item = &str> {
        ["c", "d"].into_iter()
    }
}
fn files() -> Vec<PathBuf> {
    let sources = Sources;
    let mut files = Vec::new();
    let mut parse = || {
        files.extend(sources.paths().map(|p| p.to_owned()));
    };
    parse();
    files
}
fn main() {
    let strings: Vec<String> = Sources.strs().map(|p| p.to_owned()).collect();
    println!("{:?} {:?}", files(), strings);
}
