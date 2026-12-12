use std::mem;
use std::path::{Path, PathBuf};

type LocalPath = Path;

struct Temporary {
    path: Box<LocalPath>,
}

impl Temporary {
    fn keep(mut self) -> PathBuf {
        mem::replace(&mut self.path, PathBuf::new().into_boxed_path()).into()
    }
}

fn main() {
    let value = Temporary {
        path: PathBuf::from("keep").into_boxed_path(),
    };
    let converted = PathBuf::from("convert").into_boxed_path().into_path_buf();
    let direct: Box<Path> = Box::from(Path::new("direct"));
    let raw = Box::into_raw(direct);
    let recovered: Box<Path> = unsafe { Box::from_raw(raw) };
    println!(
        "{} {} {}",
        value.keep().display(),
        converted.display(),
        label(&recovered)
    );
}

fn label(path: &Path) -> &str {
    path.to_str().unwrap()
}
