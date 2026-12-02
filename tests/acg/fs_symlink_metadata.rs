// fs::symlink_metadata (lstat: the link's own) beside fs::metadata, and Metadata::modified / accessed
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};
fn main() {
    // (a file of this build's own, beside the executable)
    let f = format!("{}.txt", std::env::args().next().unwrap());
    fs::write(&f, "hello").unwrap();
    let m = fs::metadata(&f).unwrap();
    let s = fs::symlink_metadata(&f).unwrap();
    println!("{} {} {} {}", m.is_file(), m.len(), s.is_file(), s.is_symlink());
    // (/proc/self/exe is a symlink to the executable)
    let l = fs::symlink_metadata("/proc/self/exe").unwrap();
    let t = fs::metadata("/proc/self/exe").unwrap();
    println!("{} {}", l.is_symlink(), t.is_file());
    let mt = m.modified().unwrap();
    println!("{}", mt.duration_since(UNIX_EPOCH).unwrap().as_secs() > 1_700_000_000);
    println!("{}", mt <= SystemTime::now());
    println!("{}", m.accessed().is_ok());
    match fs::symlink_metadata("/nonexistent/dir/x") {
        Ok(_) => println!("?"),
        Err(e) => println!("{:?}", e.kind()),
    }
    fs::remove_file(&f).unwrap();
}
