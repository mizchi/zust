use std::path::PathBuf;

fn copy_path(path: &PathBuf) -> PathBuf {
    (**path).to_owned()
}

fn copy_label(label: &str) -> String {
    (*label).to_owned()
}

fn main() {
    let path = PathBuf::from("some/file");
    println!("{:?} {}", copy_path(&path), copy_label("label"));
}
