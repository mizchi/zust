// `std::os::unix::fs::FileExt` reads and writes a file at an offset
// without moving its cursor: `read_at`/`write_at` and their looping
// defaults `read_exact_at` (an `UnexpectedEof` past the end) and
// `write_all_at`, called as methods and by the trait's path.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;

fn read_from_one(f: &File, b: &mut [u8]) -> std::io::Result<()> {
    FileExt::read_exact_at(f, b, 1)
}

fn main() {
    let p = std::env::temp_dir().join(format!("zust_file_ext_{}", std::process::id()));
    {
        let mut f = File::create(&p).unwrap();
        f.write_all(b"hello, world").unwrap();
    }
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
    f.seek(SeekFrom::Start(3)).unwrap();
    let mut buf = [0u8; 5];
    let n = f.read_at(&mut buf, 7).unwrap();
    println!("{} {:?}", n, std::str::from_utf8(&buf[..n]).unwrap());
    let n = f.read_at(&mut buf, 10).unwrap();
    println!("{} {:?}", n, std::str::from_utf8(&buf[..n]).unwrap());
    f.read_exact_at(&mut buf, 0).unwrap();
    println!("{:?}", std::str::from_utf8(&buf).unwrap());
    let e = f.read_exact_at(&mut buf, 10).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let mut three = [0u8; 3];
    read_from_one(&f, &mut three).unwrap();
    println!("{:?}", three);

    f.write_all_at(b"HELLO", 0).unwrap();
    println!("{}", f.write_at(b"!", 12).unwrap());
    let mut rest = String::new();
    f.read_to_string(&mut rest).unwrap();
    println!("{:?}", rest);
    drop(f);
    println!("{}", std::fs::read_to_string(&p).unwrap());
    std::fs::remove_file(&p).unwrap();
}
