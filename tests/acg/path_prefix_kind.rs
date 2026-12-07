use std::path::{Component, Path, Prefix};

fn disk(prefix: Prefix<'_>) -> Option<u8> {
    match prefix {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter),
        _ => None,
    }
}

fn path_disk(path: &Path) -> Option<u8> {
    match path.components().next() {
        Some(Component::Prefix(component)) => disk(component.kind()),
        _ => None,
    }
}

fn main() {
    println!("{:?} {:?} {:?}", disk(Prefix::Disk(b'C')), disk(Prefix::VerbatimDisk(b'D')), path_disk(Path::new("/home")));
}
