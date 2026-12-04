use std::io::{Error, ErrorKind};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

unsafe extern "C" {
    fn close(fd: i32) -> i32;
}

fn main() {
    const MISSING: &str = "/bin/sh/zust-process-fixture";
    const ENV: &str = "ZUST_PROCESS_EXEC_FIXTURE";
    let before = std::env::var(ENV).ok();
    let error = Command::new(MISSING).env_clear().env(ENV, "child").exec();
    assert_eq!(error.kind(), ErrorKind::NotADirectory);
    assert_eq!(std::env::var(ENV).ok(), before);

    let output = Command::new("sh")
        .env_clear()
        .env("PATH", "/bin:/usr/bin")
        .env(ENV, "child")
        .arg("-c")
        .arg("test ! -p /proc/self/fd/0 && printf '%s' \"$ZUST_PROCESS_EXEC_FIXTURE\"")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout.as_slice(), b"child");

    let original = std::fs::read_dir("/proc/self/fd").unwrap().count();
    for _ in 0..3 {
        let mut command = Command::new(MISSING);
        command.stdin(Stdio::piped());
        unsafe {
            command.pre_exec(|| Err(Error::new(ErrorKind::InvalidData, "hook returned an error")));
        }
        assert_eq!(command.exec().kind(), ErrorKind::InvalidData);
    }
    assert_eq!(std::fs::read_dir("/proc/self/fd").unwrap().count(), original);

    unsafe {
        close(0);
        close(2);
    }
    let result = Command::new(MISSING).stdin(Stdio::piped()).stderr(Stdio::piped()).status();
    assert_eq!(result.unwrap_err().kind(), ErrorKind::NotADirectory);
}
