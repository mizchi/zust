struct Empty;

enum Kind<T> {
    Empty,
    Ready(T),
}

impl<T> Kind<T> {
    fn empty() -> Self {
        struct Empty;
        let _proof = Empty;
        Self::Empty
    }
}

fn render(kind: Kind<u8>) -> u8 {
    struct Empty(u8);
    match kind {
        Kind::<u8>::Empty => Empty(7).0,
        Kind::Ready(value) => value,
    }
}

fn main() {
    println!("{} {}", render(Kind::empty()), render(Kind::<u8>::Ready(9)));
}
