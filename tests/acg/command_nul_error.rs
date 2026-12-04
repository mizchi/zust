// A NUL byte in a command's program, argument or directory: InvalidInput with std's message, before anything runs.
use std::process::Command;

fn main() {
    let e = Command::new("tr\0ue").status().unwrap_err();
    println!("program: {:?} / {}", e.kind(), e);
    let e = Command::new("true").arg("a\0b").status().unwrap_err();
    println!("argument: {:?} / {}", e.kind(), e);
    let e = Command::new("true").current_dir("/tm\0p").status().unwrap_err();
    println!("directory: {:?} / {}", e.kind(), e);
    let e = Command::new("true").arg("a\0b").spawn().unwrap_err();
    println!("spawn: {:?} / {}", e.kind(), e);
    let e = Command::new("true").arg("a\0b").output().unwrap_err();
    println!("output: {:?} / {}", e.kind(), e);
    // (a file's name keeps its own message)
    let e = std::fs::File::open("a\0b").unwrap_err();
    println!("file: {:?} / {}", e.kind(), e);
}
