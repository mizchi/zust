// Inside an impl of a user trait for `File`, `FileExt::read_exact_at(self,
// ..)` names the std trait's method, not the user trait's method of the
// same name that the impl itself defines.
use std::fs::File;
use std::io::Write;

#[derive(Debug)]
struct MyErr(String);

impl MyErr {
    fn io(e: std::io::Error) -> MyErr {
        MyErr(e.to_string())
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

fn main() {
    let p = std::env::temp_dir().join(format!("zust_file_ext_user_{}", std::process::id()));
    File::create(&p).unwrap().write_all(b"abcdef").unwrap();
    let f = File::open(&p).unwrap();
    let mut b = [0u8; 3];
    Read::read_exact_at(&f, &mut b, 2).unwrap();
    println!("{:?}", b);
    Read::read_exact_at(&f, &mut b, 1).unwrap();
    println!("{:?}", b);
    let r = Read::read_exact_at(&f, &mut b, 5);
    println!("{:?} {:?}", b, r);
    std::fs::remove_file(&p).unwrap();
}
