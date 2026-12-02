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
    // (a symlink given as the path: the link goes, the directory it names stays)
    let root_link = base.join("root_link");
    symlink(&keep, &root_link).unwrap();
    fs::remove_dir_all(&root_link).unwrap();
    println!("{} {}", fs::symlink_metadata(&root_link).is_err(), fs::metadata(keep.join("inner").join("k.txt")).is_ok());
    // (a regular file given as the path: an error, the file kept)
    let file = base.join("plain.txt");
    fs::write(&file, "p").unwrap();
    println!("{} {}", fs::remove_dir_all(&file).is_err(), fs::metadata(&file).is_ok());
    // (a path with a NUL is refused, by both)
    println!("{} {}", fs::remove_dir("a\0b").is_err(), fs::remove_dir_all("a\0b").is_err());
    fs::remove_dir_all(&base).unwrap();
    println!("{}", fs::metadata(&base).is_err());
}
