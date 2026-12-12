use std::path::PathBuf;

fn main() {
    let path = PathBuf::from("path").into_boxed_path();
    let _: PathBuf = path.into();
    let text: Box<str> = Box::from("text");
    let _: PathBuf = text.into();
}
