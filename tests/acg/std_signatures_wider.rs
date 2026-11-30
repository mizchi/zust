// #304: std signatures the prelude had narrower than std's: `Command::new` / `arg` of a String by value (version_check),
// `splitn` with a closure or a fn as its pattern (iana-time-zone)
use std::process::Command;
fn cmd() {
    let prog = std::env::var("NO_SUCH_VAR").unwrap_or_else(|_| "true".to_string());
    let st = Command::new(prog).status().map(|s| s.success());
    let p2 = String::from("echo");
    let a = String::from("hi");
    let o = Command::new(&p2).arg(a).arg("there").arg(&String::from("!")).output().unwrap();
    let path = std::path::PathBuf::from("printf");
    let o2 = Command::new(path).arg("%s").args(["x", "y"]).output().unwrap();
    println!("{:?} {:?} {:?}", st.ok(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o2.stdout));
}
fn main() {
    cmd();
    let t = String::from("a,b;c,d");
    let v: Vec<&str> = t.splitn(3, |c: char| c == ',' || c == ';').collect();
    let w: Vec<&str> = "x  y z".splitn(2, char::is_whitespace).collect();
    let u: Vec<&str> = "k=v=w".splitn(2, '=').collect();
    let z: Vec<&str> = "abc".splitn(0, |c: char| c == 'b').collect();
    println!("{:?} {:?} {:?} {:?}", v, w, u, z);
}
