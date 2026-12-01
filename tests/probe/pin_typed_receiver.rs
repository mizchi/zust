use std::pin::Pin;

trait Writer {
    fn flush(self: Pin<&mut Self>) -> u8;
    fn close(self: Pin<&mut Self>) -> u8;
}

impl<P> Writer for Pin<P> {
    fn flush(self: Pin<&mut Self>) -> u8 {
        11
    }

    fn close(self: Pin<&mut Self>) -> u8 {
        self.flush()
    }
}

impl Writer for Vec<u8> {
    fn flush(self: Pin<&mut Self>) -> u8 {
        self.get_mut()[0]
    }

    fn close(self: Pin<&mut Self>) -> u8 {
        self.flush()
    }
}

fn main() {
    let mut bytes = vec![22u8];
    let direct = Pin::new(&mut bytes).close();
    let mut wrapped = Pin::new(&mut bytes);
    let nested = Pin::new(&mut wrapped).close();
    println!("{direct} {nested}");
}
