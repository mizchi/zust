use std::io::{Cursor, Write, Read, Seek, SeekFrom};
fn main() {
    let mut a = [0u8; 4];
    let mut c = Cursor::new(&mut a[..]);
    println!("{:?}", c.write(b"abcdef").unwrap());
    println!("{:?}", c.write(b"x").unwrap());
    println!("{:?}", a);
    let mut v = vec![1u8];
    {
        let mut c = Cursor::new(&mut v);
        c.set_position(3);
        c.write_all(b"hi").unwrap();
        c.flush().unwrap();
    }
    println!("{:?}", v);
    let mut c = Cursor::new(vec![0u8; 3].into_boxed_slice());
    println!("{:?}", c.write(b"wxyz").unwrap());
    println!("{:?} {}", c.get_ref(), c.position());
    let mut r = Cursor::new(vec![5u8, 6, 7]);
    r.seek(SeekFrom::Start(1)).unwrap();
    let mut b = [0u8; 4];
    println!("{}", r.read(&mut b).unwrap());
}
