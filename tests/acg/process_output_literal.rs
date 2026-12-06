fn mk(status: std::process::ExitStatus) -> std::process::Output { std::process::Output { status, stdout: vec![1], stderr: vec![] } }
fn main() { let o = mk(std::process::Command::new("true").status().unwrap()); println!("{} {:?}", o.status.success(), o.stdout); }
