// A std trait's path call whose method the receiver's impl leaves to the trait's default, beside a method of the
// same name of the program's own trait for that type: the std trait's default, not the program's method that
// `x.m(..)` would reach (jiff's `FileExt::read_exact_at(self, ..)` in its `impl Read for File`)
use std::fs::File;
use std::io::Cursor;

#[derive(Debug)]
struct MyErr(std::io::Error);

impl MyErr {
    fn io(e: std::io::Error) -> MyErr {
        MyErr(e)
    }
}

trait Read {
    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> Result<(), MyErr>;
}

impl Read for File {
    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> Result<(), MyErr> {
        use std::os::unix::fs::FileExt;
        FileExt::read_exact_at(self, buf, offset).map_err(MyErr::io)
    }
}

trait Source {
    fn read_to_string(&mut self, out: &mut String) -> Result<usize, MyErr>;
}

impl Source for Cursor<Vec<u8>> {
    fn read_to_string(&mut self, out: &mut String) -> Result<usize, MyErr> {
        let n = std::io::Read::read_to_string(self, out).map_err(MyErr::io)?;
        out.push('!');
        Ok(n + 1)
    }
}

fn main() {
    let path = std::env::temp_dir().join(format!("zust_fileext_default_{}.txt", std::process::id()));
    std::fs::write(&path, b"hello").unwrap();
    let f = File::open(&path).unwrap();
    let mut b = [0u8; 3];
    println!("{} {:?}", Read::read_exact_at(&f, &mut b, 1).is_ok(), std::str::from_utf8(&b).unwrap());
    let mut big = [0u8; 9];
    match Read::read_exact_at(&f, &mut big, 0) {
        Err(MyErr(e)) => println!("{:?}", e.kind()),
        Ok(()) => println!("read"),
    }
    let _ = std::fs::remove_file(&path);

    let mut c = Cursor::new(b"abc".to_vec());
    let mut s = String::new();
    println!("{:?} {s}", Source::read_to_string(&mut c, &mut s).map_err(|e| e.0.kind()));
}
