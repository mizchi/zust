use std::path::{Path, PathBuf};
use std::sync::Arc;
mod pa { pub use core::format_args; }
pub struct L {
    path: PathBuf,
}
impl L {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
fn main() {
    let l = L { path: PathBuf::from("/a") };
    println!("{}", crate::pa::format_args!("1 {}", l.path().display()));
    let a = Arc::new(L { path: PathBuf::from("/b") });
    println!("{}", crate::pa::format_args!("2 {}", a.path().display()));
    let o = Some(Arc::new(L { path: PathBuf::from("/c") }));
    println!("{}", crate::pa::format_args!("3 {}", o.unwrap().path().display()));
}
