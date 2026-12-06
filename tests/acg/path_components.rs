use std::path::{Component, Path, PathBuf};

fn main() {
    let mut components = Path::new("//root/./α/../file//").components();
    assert_eq!(components.next(), Some(Component::RootDir));
    println!("{}", components.next_back().unwrap().as_os_str().to_str().unwrap());
    for component in components {
        println!("{}", component.as_os_str().to_str().unwrap());
    }
    let relative = Path::new(".//α/./b/..");
    assert_eq!(relative.components().next(), Some(Component::CurDir));
    let copied: PathBuf = relative.iter().collect();
    println!("{}", copied.display());
    println!("{}", Path::new("").components().next().is_none());
}
