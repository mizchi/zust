use std::pin::Pin;

thread_local! {
    static PAIR: (u8, u8) = (3, 5);
}

struct Cursor(u8);

impl Cursor {
    fn read(self: Pin<&mut Self>, offset: &u8) -> u8 {
        self.0 + *offset
    }

    fn inspect(mut self: Pin<&mut Self>) -> u8 {
        PAIR.try_with({
            let current = self.as_mut();
            |(base, _second)| current.read(base)
        }).unwrap()
    }
}

fn main() {
    let mut cursor = Cursor(7);
    println!("{}", Pin::new(&mut cursor).inspect());
}
