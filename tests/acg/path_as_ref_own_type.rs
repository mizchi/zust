// A program's type with `impl AsRef<OsStr>` and `impl AsRef<Path>` (clap_builder's builder/os_str.rs) where std takes
// `P: AsRef<Path>` / `S: AsRef<OsStr>`: Path::new, join, push, Command::arg, and the program's own generic fns
mod os_str {
    pub struct Name {
        pub name: String,
    }
    impl Name {
        pub fn as_os_str(&self) -> &std::ffi::OsStr {
            std::ffi::OsStr::new(&self.name)
        }
    }
    impl AsRef<std::ffi::OsStr> for Name {
        fn as_ref(&self) -> &std::ffi::OsStr {
            self.as_os_str()
        }
    }
    impl AsRef<std::path::Path> for Name {
        fn as_ref(&self) -> &std::path::Path {
            std::path::Path::new(self)
        }
    }
}
use os_str::Name;
use std::path::{Path, PathBuf};

fn show<P: AsRef<Path>>(p: P) -> String {
    p.as_ref().display().to_string()
}

fn main() {
    let o = Name { name: "a/b".into() };
    let p: &Path = o.as_ref();
    println!("{:?} {:?} {}", p, Path::new(&o).join("c"), show(&o));
    let mut buf = PathBuf::from("x");
    buf.push(&o);
    println!("{:?} {:?}", buf, PathBuf::from("y").join(&o));
    let mut cmd = std::process::Command::new("echo");
    cmd.arg(&o);
    println!("{}", show(Path::new(&o)));
}
