use std::pin::Pin;

struct Cursor(u8);

impl Cursor {
    fn read(self: Pin<&mut Self>) -> u8 { self.0 }
}

fn main() {
    let mut cursor = Cursor(7);
    let read = {
        let current = Pin::new(&mut cursor);
        || current.read()
    };
    println!("{}", read());
    println!("{}", read());
}
