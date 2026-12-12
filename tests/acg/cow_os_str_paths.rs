use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

type OsText = OsStr;

fn compiler<'a>(name: Option<&'a OsStr>) -> Option<(PathBuf, Option<Cow<'a, OsText>>)> {
    if name.is_none() {
        return Some((PathBuf::from("cc"), Some(Cow::Owned(OsString::from("built-in")))));
    }
    Some((PathBuf::from("cc"), name.map(Cow::Borrowed)))
}

fn setting<'s>(value: &'s Cow<'_, OsText>) -> &'s OsStr {
    value.as_ref()
}

fn main() {
    let (_, borrowed) = compiler(Some(OsStr::new("env"))).unwrap();
    let (_, owned) = compiler(None).unwrap();
    let borrowed = borrowed.unwrap();
    let owned = owned.unwrap();
    let extra: Cow<'_, OsStr> = Cow::from(OsStr::new("extra"));
    println!("{} {} {}", Path::new(&borrowed).display(), Path::new(&owned).display(), Path::new(setting(&extra)).display());
}
