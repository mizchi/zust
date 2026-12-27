use std::path::PathBuf;

struct Env;
impl From<Env> for PathBuf {
    fn from(_: Env) -> Self {
        PathBuf::from("env")
    }
}

fn main() {
    const SOURCES: &[&str] = &["first", "second"];
    let paths = SOURCES.iter().map(PathBuf::from).collect::<Vec<PathBuf>>();
    let own = [Env]
        .into_iter()
        .map(PathBuf::from)
        .collect::<Vec<PathBuf>>();
    println!("{paths:?} {own:?}");
}
