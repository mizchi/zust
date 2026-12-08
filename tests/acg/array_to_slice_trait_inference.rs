struct Word(u16);

trait Bits {
    fn bits(&self) -> &[u16];
}

impl Bits for [Word] {
    fn bits(&self) -> &[u16] {
        &[7]
    }
}

trait Cast {
    fn slice<T>(&self) -> &[T];
}

impl Cast for [u16] {
    fn slice<T>(&self) -> &[T] {
        &[]
    }
}

trait Count {
    fn count(&self) -> u8;
}

impl Count for [Word] {
    fn count(&self) -> u8 {
        self.first().map_or(0, |word| word.0 as u8)
    }
}

fn main() {
    let words = [Word(3)];
    let bits = words.bits();
    println!("{} {}", bits[0], bits.slice::<Word>().count());
}
