use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::Arc;

struct Env;

impl From<&Env> for PathBuf {
    fn from(_: &Env) -> Self {
        PathBuf::from("fallback")
    }
}

struct Setting(Arc<str>);

impl AsRef<OsStr> for Setting {
    fn as_ref(&self) -> &OsStr {
        OsStr::new(self.0.as_ref())
    }
}

fn main() {
    let value: Arc<OsStr> = Arc::from(OsStr::new("nvcc"));
    let supplied = PathBuf::from(&value);
    let fallback = PathBuf::from(&Env);
    let setting = PathBuf::from(&Setting(Arc::from("cc")));
    let via_trait: PathBuf = From::from(&value);
    let via_into: PathBuf = (&value).into();
    println!("{} {} {} {} {}", supplied.display(), fallback.display(), setting.display(), via_trait.display(), via_into.display());
}
