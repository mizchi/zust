//! CVE-2022-21658 (std, fixed in 1.58.1): `fs::remove_dir_all` checked whether an entry was a symlink and then
//! removed it recursively, so a symlink swapped in between made it delete outside the tree (a TOCTOU race). Here a
//! thread keeps swapping a directory of the tree for a symlink to a directory outside it while the main thread
//! removes the tree; the file outside must survive every round. A root named with a trailing separator, whose last
//! component is a symlink, must not be followed either (rustc's std follows it, deletes what the link names and then
//! fails: so rustc panics at the assert, which this case's expectation allows).
//@ cve: CVE-2022-21658
//@ expect: safe
use std::ffi::CString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

unsafe extern "C" {
    #[link_name = "symlink"]
    fn c_symlink(target: *const u8, link: *const u8) -> i32;
}

fn symlink(target: &PathBuf, link: &PathBuf) -> bool {
    symlink_str(target.to_str().unwrap(), link.to_str().unwrap())
}

fn symlink_str(target: &str, link: &str) -> bool {
    let t = CString::new(target).unwrap();
    let l = CString::new(link).unwrap();
    unsafe { c_symlink(t.as_ptr() as *const u8, l.as_ptr() as *const u8) == 0 }
}

fn main() {
    let name = format!("zust_cve_2022_21658_{}", std::process::id());
    let base = std::env::temp_dir().join(&name);
    let _ = fs::remove_dir_all(&base);
    let outside = base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.txt");
    fs::write(&secret, "s").unwrap();
    let mut kept = true;
    for round in 0..50 {
        let tn = format!("tree{}", round);
        let tree = base.join(&tn);
        for i in 0..20 {
            let dn = format!("d{}", i);
            let d = tree.join(&dn);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("f.txt"), "f").unwrap();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let tree2 = tree.clone();
        let outside2 = outside.clone();
        let swapper = thread::spawn(move || {
            let mut i = 0;
            while !stop2.load(Ordering::SeqCst) {
                let dn = format!("d{}", i % 20);
                let mn = format!("m{}", i);
                let d = tree2.join(&dn);
                let moved = tree2.join(&mn);
                if fs::rename(&d, &moved).is_ok() {
                    symlink_str(outside2.to_str().unwrap(), d.to_str().unwrap());
                }
                i += 1;
            }
        });
        let _ = fs::remove_dir_all(&tree);
        stop.store(true, Ordering::SeqCst);
        swapper.join().unwrap();
        let _ = fs::remove_dir_all(&tree);
        if fs::metadata(&secret).is_err() {
            kept = false;
            fs::write(&secret, "s").unwrap();
        }
    }
    if kept {
        println!("ok: the swapped-in symlinks were not followed");
    } else {
        println!("FAILED: a swapped-in symlink was followed");
    }
    let link = base.join("link");
    assert!(symlink(&outside, &link));
    let with_slash = format!("{}/", link.to_str().unwrap());
    let _ = fs::remove_dir_all(&with_slash);
    assert!(fs::metadata(&secret).is_ok(), "the trailing separator root was followed");
    println!("ok: a symlink root named with a trailing separator was not followed");
    fs::remove_dir_all(&base).unwrap();
}
