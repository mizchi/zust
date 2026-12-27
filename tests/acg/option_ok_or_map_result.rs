use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

fn directory(base: Option<&Path>, owned: Option<PathBuf>) -> Result<Cow<'_, Path>, u8> {
    match base {
        Some(p) => Ok(Cow::Borrowed(p)),
        None => owned.map(Cow::Owned).ok_or_else(|| 9u8),
    }
}
fn root(value: Option<PathBuf>) -> Result<Cow<'static, Path>, u8> {
    value.map(Cow::Owned).ok_or(4)
}
fn main() {
    println!("{:?}", directory(Some(Path::new("base")), None));
    println!("{:?}", directory(None, Some(PathBuf::from("owned"))));
    println!("{:?}", directory(None, None));
    println!("{:?}", root(Some(PathBuf::from("other"))));
    println!("{:?}", root(None));
}
