use std::ffi::OsStr;
use std::path::Path;

struct Text<const N: usize>;

impl<const N: usize> AsRef<str> for Text<N> {
    fn as_ref(&self) -> &str {
        "text"
    }
}

impl<const CAP: usize> AsRef<Path> for Text<CAP> {
    fn as_ref(&self) -> &Path {
        Path::new("path")
    }
}

impl<const N: usize> AsRef<OsStr> for Text<N> {
    fn as_ref(&self) -> &OsStr {
        OsStr::new("os")
    }
}

fn main() {
    let value = Text::<8>;
    let text = <Text<8> as AsRef<str>>::as_ref(&value);
    let path = <Text<8> as AsRef<Path>>::as_ref(&value);
    let os = <Text<8> as AsRef<OsStr>>::as_ref(&value);
    assert_eq!(os.as_encoded_bytes(), b"os");
    let text_method: &str = value.as_ref();
    let path_method: &Path = value.as_ref();
    let os_method: &OsStr = value.as_ref();
    assert_eq!(text_method, text);
    assert_eq!(path_method.as_os_str().as_encoded_bytes(), b"path");
    assert_eq!(os_method.as_encoded_bytes(), b"os");
    println!("{} {}", text, path.display());
}
