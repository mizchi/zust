// std::env::{current_dir, set_current_dir}, and std::process's types named through the module.
use std::env;
use std::process;
fn main() {
    let here = env::current_dir().unwrap();
    println!("{}", here.is_absolute());
    env::set_current_dir("/").unwrap();
    println!("{:?}", env::current_dir().unwrap());
    println!("{:?}", env::set_current_dir("/no/such/dir").map_err(|e| e.kind()));
    let mut c = process::Command::new("sh");
    c.arg("-c").arg("exit 7").stdin(process::Stdio::null());
    let st: process::ExitStatus = c.status().unwrap();
    println!("{:?} {}", st.code(), st);
    let child: process::Child = process::Command::new("true").spawn().unwrap();
    let out: process::Output = child.wait_with_output().unwrap();
    println!("{} {}", out.status.success(), out.stdout.len());
    env::set_current_dir(&here).unwrap();
    println!("{}", env::current_dir().unwrap() == here);
}
