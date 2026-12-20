use std::io::{Cursor, Read};

fn takes_read<R: Read>(r: R) -> R {
    r
}

fn main() {
    let c = takes_read(Cursor::new(Vec::<u8>::new()));
    println!("pos {}", c.position());

    fn buffered<T: std::io::BufRead>(t: T) -> T {
        t
    }
    let c = buffered(Cursor::new(&b"foo"[..]));
    println!("{}", c.position());
}
