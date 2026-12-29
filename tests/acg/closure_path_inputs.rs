use std::ffi::OsString;
use std::path::{Path, PathBuf};

struct Env;
impl From<Env> for PathBuf {
    fn from(_: Env) -> Self {
        PathBuf::from("env")
    }
}

fn current_dir() -> &'static str {
    "local"
}

mod library {
    use std::env;
    pub fn has_directory() -> bool {
        env::current_dir().unwrap().is_dir()
    }
}

fn paths(dir: &Path) {
    let mut include = dir.as_os_str().to_os_string();
    include.push(OsString::from(String::from(std::path::MAIN_SEPARATOR)));
    let mut paths = Vec::new();
    let mut add = |source, target| {
        let src = PathBuf::from(source);
        paths.push((src, PathBuf::from(target)));
    };
    add("a", "b");
    add("c", "d");
    println!("{:?} {:?}", include, paths);
}

fn main() {
    paths(Path::new("root"));
    println!("{} {}", current_dir(), library::has_directory());
}
