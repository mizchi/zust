use std::{borrow::Cow, ffi::OsStr, path::Path};

fn main() {
    let os: Cow<'_, OsStr> = Cow::Borrowed(OsStr::new("os"));
    let text: Cow<'_, str> = Cow::Borrowed("text");
    println!("{}", Path::new(&os).display());
    println!("{}", Path::new(&text).display());
}
