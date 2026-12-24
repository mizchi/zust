// std::process::{Child, ChildStdin, ChildStdout, Stdio}, Command::spawn and the streams / directory / environment a
// Command gives its child, and the methods of std::os::unix::process::{CommandExt, ExitStatusExt} (mio, tokio).
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Output, Stdio};

fn run(c: &mut Command) -> Output {
    c.output().unwrap()
}

fn feed(mut input: ChildStdin, text: &str) {
    input.write_all(text.as_bytes()).unwrap();
}

fn slurp(mut out: ChildStdout) -> String {
    let mut s = String::new();
    out.read_to_string(&mut s).unwrap();
    s
}

fn main() {
    // spawn with pipes, write to the child, read its answer
    let mut child: Child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    println!("{:?}", child.stderr.is_none());
    feed(child.stdin.take().unwrap(), "hello child\n");
    let text = slurp(child.stdout.take().unwrap());
    let st = child.wait().unwrap();
    println!("{:?} {} {:?}", text, st, st.code());
    println!("{}", child.id() > 0);
    // (waited for already: the same status again, and kill is Ok)
    println!("{:?} {:?}", child.wait().unwrap().code(), child.kill().is_ok());
    println!("{:?}", child.try_wait().unwrap().map(|s| s.success()));

    // wait_with_output
    let child = Command::new("sh").arg("-c").arg("echo out; echo err >&2; exit 3").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let out = child.wait_with_output().unwrap();
    println!("{:?} {:?} {:?}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr), out.status.code());

    // kill and the signal
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    println!("{:?}", child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    let st = child.wait().unwrap();
    println!("{} | {:?} {:?} {} {}", st, st.code(), st.signal(), st.success(), st.core_dumped());

    // null and inherit
    let st = Command::new("sh").arg("-c").arg("cat; echo quiet").stdin(Stdio::null()).stdout(Stdio::null()).status().unwrap();
    println!("{}", st.success());
    let out = run(Command::new("sh").arg("-c").arg("read x; echo \"[$x]\"").stdin(Stdio::null()));
    println!("{:?}", String::from_utf8_lossy(&out.stdout));

    // a file as a stream
    let path = std::env::temp_dir().join(format!("zust_proc_{}.txt", std::process::id()));
    let f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
    let st = Command::new("echo").arg("to a file").stdout(Stdio::from(f)).status().unwrap();
    println!("{} {:?}", st.success(), std::fs::read_to_string(&path).unwrap());
    let f = File::open(&path).unwrap();
    let out = Command::new("cat").stdin(f).output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    std::fs::remove_file(&path).unwrap();

    // one child's output as another's input
    let mut a = Command::new("echo").arg("through a pipe").stdout(Stdio::piped()).spawn().unwrap();
    let b = Command::new("tr").arg("a-z").arg("A-Z").stdin(Stdio::from(a.stdout.take().unwrap())).output().unwrap();
    a.wait().unwrap();
    println!("{:?}", String::from_utf8_lossy(&b.stdout));

    // the directory and the environment
    let out = Command::new("pwd").current_dir("/").output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    let out = Command::new("sh").arg("-c").arg("echo $A-$B-${HOME:-none}").env("A", "1").env("B", "2").env_remove("HOME").output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    let out = Command::new("/usr/bin/env").env_clear().env("ONLY", "this").output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    let out = Command::new("sh").arg("-c").arg("echo $X$Y").envs([("X", "x"), ("Y", "y")]).output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));

    // CommandExt
    let out = Command::new("sh").arg0("renamed").arg("-c").arg("echo $0").output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    let mut c = Command::new("sh");
    c.arg("-c").arg("pwd");
    unsafe extern "C" {
        fn chdir(path: *const u8) -> i32;
    }
    unsafe {
        c.pre_exec(|| {
            if chdir(b"/tmp\0".as_ptr()) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    let out = c.output().unwrap();
    println!("{:?}", String::from_utf8_lossy(&out.stdout));
    let mut c = Command::new("true");
    unsafe {
        c.pre_exec(|| Err(std::io::Error::from_raw_os_error(13)));
    }
    println!("{:?}", c.status().map_err(|e| e.raw_os_error()));
    let st = Command::new("true").process_group(0).status().unwrap();
    println!("{}", st.success());

    // a program that is not there
    let e = Command::new("/no/such/program").spawn().unwrap_err();
    println!("{:?}", e.kind());

    // ExitStatusExt
    let st = ExitStatus::from_raw(0x300);
    println!("{} {:?} {:?} {}", st, st.code(), st.signal(), st.into_raw());
    let st = ExitStatus::from_raw(9);
    println!("{} | {:?} {:?}", st, st.code(), st.signal());
    let st = ExitStatus::from_raw(0x8b);
    println!("{} | {} {:?}", st, st.core_dumped(), st);
    let st = ExitStatus::from_raw(0x137f);
    println!("{} | {:?} {}", st, st.stopped_signal(), st.continued());
    println!("{} {}", ExitStatus::from_raw(0xffff), ExitStatus::default());
    println!("{:?} {:#?}", st, ExitStatus::from_raw(0x300));
    println!("{:?} {:?}", Stdio::piped(), Stdio::inherit());
    let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    println!("{:?}", child);
    println!("{:?}", child.stdin);
    drop(child.stdin.take());
    println!("{}", child.wait().unwrap());
}
