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

fn cmd_env() {
    unsafe {
        std::env::set_var("ZUST_COMMAND_ENV", "parent");
        std::env::set_var("ZUST_COMMAND_INHERIT", "inherited");
    }
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg("printf '%s:%s:%s' \"$ZUST_COMMAND_ENV\" \"$ZUST_COMMAND_INHERIT\" \"$PATH\"")
        .env("ZUST_COMMAND_ENV", "first")
        .env(String::from("ZUST_COMMAND_ENV"), &std::ffi::OsString::from("child"))
        .env("PATH", "/bin");
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"child:inherited:/bin");
    assert_eq!(std::env::var("ZUST_COMMAND_ENV").unwrap(), "parent");

    let missing = Command::new("sh").env("PATH", "/dev/null").status();
    assert!(missing.is_err());
    let invalid = Command::new("true").env("ZUST_COMMAND_ENV", "a\0b").status();
    assert_eq!(invalid.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
}

fn main() {
    cmd();
    cmd_env();
    let t = String::from("a,b;c,d");
    let v: Vec<&str> = t.splitn(3, |c: char| c == ',' || c == ';').collect();
    let w: Vec<&str> = "x  y z".splitn(2, char::is_whitespace).collect();
    let u: Vec<&str> = "k=v=w".splitn(2, '=').collect();
    let z: Vec<&str> = "abc".splitn(0, |c: char| c == 'b').collect();
    println!("{:?} {:?} {:?} {:?}", v, w, u, z);
}
