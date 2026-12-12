use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Options {
    compiler: Option<Arc<Path>>,
    label: Option<&'static str>,
}

impl Options {
    fn owned_values(&self) -> (PathBuf, String) {
        let compiler = if let Some(value) = &self.compiler {
            (**value).to_owned()
        } else {
            PathBuf::new()
        };
        let label = if let Some(value) = &self.label {
            (**value).to_owned()
        } else {
            String::new()
        };
        (compiler, label)
    }
}

fn path_from_reference(value: &Arc<Path>) -> PathBuf {
    (**value).to_owned()
}

fn owned_generic<Path: Clone>(value: &Arc<Path>) -> Path {
    (**value).to_owned()
}

fn main() {
    let compiler: Arc<Path> = Arc::from(Path::new("usr/lib"));
    let from_reference = path_from_reference(&compiler);
    let options = Options { compiler: Some(compiler), label: Some("compiler") };
    let (path, label) = options.owned_values();
    let generic = Arc::new(4u8);
    println!("{} {} {label} {}", from_reference.display(), path.display(), owned_generic(&generic));
}
