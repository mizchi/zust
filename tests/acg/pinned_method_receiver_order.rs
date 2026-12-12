use std::pin::Pin;

trait Fill {
    fn fill(self: Pin<&mut Self>) -> usize;
}

struct Stream<T> {
    value: T,
}

impl<T> Stream<T> {
    fn fill(self) -> usize { 41 }
}

impl<T> Fill for Stream<T> {
    fn fill(self: Pin<&mut Self>) -> usize { 42 }
}

impl<T: Unpin> Stream<T> {
    fn read(mut self: Pin<&mut Self>) -> usize {
        self.as_mut().fill()
    }
}

struct Marker;

mod extension {
    use super::{Marker, Pin};

    pub trait Select {
        fn select(self: Pin<&mut Self>) -> usize;
    }

    impl Select for Marker {
        fn select(self: Pin<&mut Self>) -> usize { 20 }
    }
}

impl Marker {
    fn select(&self) -> usize { 10 }
}

mod without_extension {
    use super::{Marker, Pin};

    pub fn select(marker: Pin<&mut Marker>) -> usize {
        marker.select()
    }
}

mod with_extension {
    use super::{extension::Select, Marker, Pin};

    pub fn select(marker: Pin<&mut Marker>) -> usize {
        marker.select()
    }
}

fn main() {
    let mut stream = Stream { value: 1 };
    let result = Pin::new(&mut stream).read();
    let value = stream.value;
    let unpinned = stream.fill();
    println!("{} {} {}", value, result, unpinned);
    let mut marker = Marker;
    let first = without_extension::select(Pin::new(&mut marker));
    let second = with_extension::select(Pin::new(&mut marker));
    println!("{} {}", first, second);
}
