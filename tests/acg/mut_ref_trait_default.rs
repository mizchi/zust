// A by-value default method can take the mutable reference itself as Self.
trait ReadByte {
    fn read(&mut self) -> u8;

    fn take(mut self) -> u8
    where
        Self: Sized,
    {
        self.read()
    }

    fn read_one(&mut self) -> u8 {
        self.take()
    }
}

impl<T: ReadByte + ?Sized> ReadByte for &mut T {
    fn read(&mut self) -> u8 {
        (**self).read()
    }
}

struct Counter(u8);

impl ReadByte for Counter {
    fn read(&mut self) -> u8 {
        self.0 += 1;
        self.0
    }
}

fn read_twice<T: ReadByte>(reader: &mut T) -> (u8, u8) {
    (reader.take(), reader.take())
}

fn main() {
    let mut counter = Counter(10);
    assert_eq!(counter.read_one(), 11);
    assert_eq!(read_twice(&mut counter), (12, 13));
    assert_eq!(counter.0, 13);
}
