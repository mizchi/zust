use std::path::{Path, PathBuf};

struct Holder(PathBuf);
impl Holder {
    fn borrowed(&self) -> &Path { self.0.as_path() }
    fn label(&self) -> &str { "literal" }
}

fn view(holder: &Holder) -> &Path { holder.borrowed() }

fn owned_in_closure(path: &Path, label: &str) -> (PathBuf, String) {
    let saved = || (path.to_owned(), label.to_owned());
    saved()
}

fn main() {
    let holder = Holder(PathBuf::from("some/file"));
    let from_method: PathBuf = holder.borrowed().to_owned();
    let local = view(&holder);
    let from_function: PathBuf = local.to_owned();
    let ordinary: String = holder.label().to_owned();
    let (captured, label) = owned_in_closure(holder.borrowed(), holder.label());
    assert_eq!(from_method.to_str(), Some("some/file"));
    assert_eq!(from_function.to_str(), Some("some/file"));
    assert_eq!(captured.to_str(), Some("some/file"));
    assert_eq!(ordinary, "literal");
    assert_eq!(label, "literal");
}
