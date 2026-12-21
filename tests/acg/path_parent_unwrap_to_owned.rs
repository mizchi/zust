use std::path::{Path, PathBuf};

struct Paths(Vec<Result<PathBuf, String>>);
impl Iterator for Paths {
    type Item = Result<PathBuf, String>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() { None } else { Some(self.0.remove(0)) }
    }
}
fn glob_with(p: &str) -> Result<Paths, ()> {
    Ok(Paths(vec![Ok(PathBuf::from(p)), Err("bad".to_string()), Ok(PathBuf::from("/usr/lib/libclang-cpp.so"))]))
}

fn search(directory: &Path, filenames: &[String]) -> Vec<(PathBuf, String)> {
    let paths = filenames.iter().map(|f| directory.join(f).to_str().unwrap().to_owned());
    paths
        .map(|p| glob_with(&p))
        .filter_map(Result::ok)
        .flatten()
        .filter_map(|p| {
            let path = p.ok()?;
            let filename = path.file_name()?.to_str().unwrap();
            if filename.contains("-cpp.") {
                return None;
            }
            Some((path.parent().unwrap().to_owned(), filename.into()))
        })
        .collect::<Vec<_>>()
}

fn main() {
    let found = search(Path::new("/usr/lib"), &["libclang.so".to_string(), "libz.so".to_string()]);
    println!("{:?}", found);
    println!("{:?} {:?}", parents(Path::new("/a/b")), Path::new("/c").to_path_buf());
}

fn parents(p: &Path) -> Vec<PathBuf> {
    vec![p.parent().unwrap().to_owned(), p.parent().expect("a parent").to_owned()]
}

