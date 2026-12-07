use std::pin::Pin;

trait Read {
    fn read(self: Pin<&mut Self>) -> u32;

    fn defaulted(self: Pin<&mut Self>) -> u32 {
        self.read()
    }
}

impl<R: Read + Unpin + ?Sized> Read for &mut R {
    fn read(self: Pin<&mut Self>) -> u32 {
        Pin::new(&mut **self.get_mut()).read() + 10
    }

    fn defaulted(self: Pin<&mut Self>) -> u32 {
        Pin::new(&mut **self.get_mut()).defaulted() + 100
    }
}

struct Input(u32);

impl Read for Input {
    fn read(mut self: Pin<&mut Self>) -> u32 {
        self.0 += 1;
        self.0
    }
}

struct Reader<'a, R: ?Sized> {
    inner: &'a mut R,
}

fn read<R: Read + Unpin + ?Sized>(reader: &mut Reader<'_, R>) -> (u32, u32) {
    let read = Pin::new(&mut reader.inner).read();
    (read, Pin::new(&mut reader.inner).defaulted())
}

fn main() {
    let mut input = Input(30);
    let mut reader = Reader { inner: &mut input };
    println!("{:?} {}", read(&mut reader), input.0);
}
