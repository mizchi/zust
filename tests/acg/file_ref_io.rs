// `impl Read / Write / Seek for &File`, and a trait's default `&mut self` methods of a local that is the reference
// (mio's pipe: `|mut sender| sender.flush()`).
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

// (a shared File reads and writes: `impl Read for &File` and the others)
fn put(mut f: &File, text: &str) -> std::io::Result<()> {
    f.write_all(text.as_bytes())?;
    f.flush()
}

fn all(mut f: &File) -> String {
    f.seek(SeekFrom::Start(0)).unwrap();
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    s
}

fn with<R>(f: &File, op: impl FnOnce(&File) -> std::io::Result<R>) -> std::io::Result<R> {
    op(f)
}

// (Write's default methods of a `mut` parameter that is the reference: `&mut f` of a local in memory)
fn finish(mut f: &File, mut s: &std::net::TcpStream, send: bool) -> std::io::Result<()> {
    f.write_all(b"")?;
    f.flush()?;
    if send {
        s.write_all(b"")?;
        s.flush()?;
    }
    Ok(())
}

fn main() {
    let path = std::env::temp_dir().join(format!("zust_file_ref_{}.txt", std::process::id()));
    let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    put(&f, "one\n").unwrap();
    put(&f, "two\n").unwrap();
    println!("{:?}", all(&f));
    // (as mio's pipe does: a closure given the shared file, with a `mut` binding of the reference)
    let n = with(&f, |mut file| file.write(b"three\n")).unwrap();
    println!("{n}");
    with(&f, |mut file| file.flush()).unwrap();
    let mut buf = [0u8; 3];
    let got = with(&f, |mut file| {
        file.seek(SeekFrom::Start(4))?;
        file.read(&mut buf)
    })
    .unwrap();
    println!("{} {:?}", got, std::str::from_utf8(&buf).unwrap());
    println!("{:?}", (&f).seek(SeekFrom::End(0)).unwrap());
    let mut r = &f;
    r.rewind().unwrap();
    let mut first = [0u8; 4];
    r.read_exact(&mut first).unwrap();
    println!("{:?} {:?}", first, all(&f));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    println!("{:?}", finish(&f, &stream, true).is_ok());
    drop(f);
    std::fs::remove_file(&path).unwrap();
}
