use std::fs;
use std::ffi::CString;
use std::path::PathBuf;

unsafe extern "C" {
    #[link_name = "symlink"]
    fn c_symlink(target: *const u8, link: *const u8) -> i32;
}

fn symlink(target: &PathBuf, link: &PathBuf) -> Result<(), ()> {
    let t = CString::new(target.to_str().unwrap()).unwrap();
    let l = CString::new(link.to_str().unwrap()).unwrap();
    if unsafe { c_symlink(t.as_ptr() as *const u8, l.as_ptr() as *const u8) } == 0 { Ok(()) } else { Err(()) }
}

fn main() {
    let name = format!("zust_rmall_{}", std::process::id());
    let base = std::env::temp_dir().join(&name);
    let _ = fs::remove_dir_all(&base);
    let keep = base.join("keep");
    let tree = base.join("tree");
    fs::create_dir_all(keep.join("inner")).unwrap();
    fs::write(keep.join("inner").join("k.txt"), "k").unwrap();
    fs::create_dir_all(tree.join("a").join("b")).unwrap();
    fs::write(tree.join("a").join("b").join("f.txt"), "f").unwrap();
    // (a symlink inside the tree to a directory outside it: removed, its target kept)
    symlink(&keep, &tree.join("a").join("link")).unwrap();
    fs::remove_dir_all(&tree).unwrap();
    println!("{} {}", fs::metadata(&tree).is_err(), fs::metadata(keep.join("inner").join("k.txt")).is_ok());
    let root_link = base.join("root_link");
    symlink(&keep, &root_link).unwrap();
    // A trailing separator requires a directory: an error, the link kept. (That the directory it names keeps its
    // entries is checked by tests/security/cve_2022_21658_remove_dir_all: rustc's std deletes them, so it is not
    // printed here, where the output is rustc's.)
    let with_separator = format!("{}/", root_link.display());
    let rejected = fs::remove_dir_all(&with_separator).is_err();
    println!("{} {}", rejected, fs::symlink_metadata(&root_link).is_ok());
    // (put back for rustc, whose std emptied it)
    fs::create_dir_all(keep.join("inner")).unwrap();
    fs::write(keep.join("inner").join("k.txt"), "k").unwrap();
    // A plain root symlink can be removed while leaving its target intact.
    fs::remove_dir_all(&root_link).unwrap();
    println!("{} {}", fs::symlink_metadata(&root_link).is_err(), fs::metadata(keep.join("inner").join("k.txt")).is_ok());
    // (a path with a NUL is refused, by both)
    println!("{} {}", fs::remove_dir("a\0b").is_err(), fs::remove_dir_all("a\0b").is_err());
    // (a regular file given as the path: an error, the file kept)
    let file = keep.join("inner").join("k.txt");
    println!("{} {}", fs::remove_dir_all(&file).is_err(), fs::metadata(&file).is_ok());
    fs::remove_dir_all(&base).unwrap();
    println!("{}", fs::metadata(&base).is_err());
}
