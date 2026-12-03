// std::io's Stdout / Stderr and their locks as io::Write, and IsTerminal
use std::io::{self, IsTerminal, Write};

fn emit<W: Write>(w: &mut W, s: &str) -> io::Result<()> {
    w.write_all(s.as_bytes())?;
    w.flush()
}

fn term<T: IsTerminal>(t: &T) -> bool {
    t.is_terminal()
}

unsafe extern "C" {
    fn open(path: *const i8, flags: i32, ...) -> i32;
    fn dup2(from: i32, to: i32) -> i32;
    fn close(fd: i32) -> i32;
    fn fopen(path: *const i8, mode: *const i8) -> *mut std::ffi::c_void;
    fn fputc(byte: i32, stream: *mut std::ffi::c_void) -> i32;
    fn fclose(stream: *mut std::ffi::c_void) -> i32;
}

fn flush_ignores_other_streams() {
    unsafe {
        let other = fopen(b"/dev/full\0".as_ptr() as *const i8, b"w\0".as_ptr() as *const i8);
        assert!(!other.is_null());
        assert_eq!(fputc(65, other), 65);
        let stdout_ok = Write::flush(&mut io::stdout()).is_ok();
        let other_failed = fclose(other) != 0;
        assert!(stdout_ok && other_failed);
    }
}

fn full_stdout() -> (bool, bool) {
    unsafe {
        let full = open(b"/dev/full\0".as_ptr() as *const i8, 1);
        assert!(full >= 0);
        assert_eq!(dup2(full, 1), 1);
        close(full);
        let mut out = io::stdout();
        let write_error = Write::write(&mut out, b"pending").is_err();
        let flush_error = Write::flush(&mut out).is_err();
        let sink = open(b"/dev/null\0".as_ptr() as *const i8, 1);
        assert!(sink >= 0);
        assert_eq!(dup2(sink, 1), 1);
        close(sink);
        (write_error, flush_error)
    }
}

fn main() -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(b"bytes to stdout\n")?;
    emit(&mut out, "generic stdout\n")?;
    {
        let mut l = out.lock();
        l.write_all(b"locked\n")?;
        writeln!(l, "fmt {}", 1)?;
        emit(&mut l, "generic lock\n")?;
    }
    let n = out.write(b"abc\n")?;
    println!("wrote {}", n);
    let mut err = io::stderr();
    err.write_all(b"to stderr\n")?;
    writeln!(err, "err {}", 2)?;
    emit(&mut err, "generic stderr\n")?;
    let mut el = io::stderr().lock();
    el.write_all(b"stderr lock\n")?;
    writeln!(el, "lock {}", 3)?;
    el.flush()?;
    drop(el);
    let d: &mut dyn Write = &mut out;
    d.write_all(b"dyn\n")?;
    let f = std::fs::File::open("/dev/null")?;
    println!("{} {}", f.is_terminal(), term(&f));
    io::stdout().flush()?;
    flush_ignores_other_streams();
    let (write_error, flush_error) = full_stdout();
    eprintln!("{} {}", write_error, flush_error);
    Ok(())
}
