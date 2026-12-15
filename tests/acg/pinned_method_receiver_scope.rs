use std::pin::Pin;

pub struct Stream;

mod first {
    use super::{Pin, Stream};

    pub trait First {
        fn fill(self: Pin<&mut Self>) -> usize;
    }

    impl First for Stream {
        fn fill(self: Pin<&mut Self>) -> usize { 1 }
    }
}

mod second {
    use super::{Pin, Stream};

    pub trait Second {
        fn fill(self: Pin<&mut Self>) -> usize;
    }

    impl Second for Stream {
        fn fill(self: Pin<&mut Self>) -> usize { 2 }
    }
}

mod uses_first {
    use super::{first::First, Pin, Stream};

    pub fn fill(stream: Pin<&mut Stream>) -> usize {
        stream.fill()
    }
}

mod uses_second {
    use super::{second::Second, Pin, Stream};

    pub fn fill(stream: Pin<&mut Stream>) -> usize {
        stream.fill()
    }
}

// The receiver method must use the imports of its own module even when module expansion puts both on one line.
mod inline_first { use super::{first::First, Pin, Stream}; pub fn fill(stream: Pin<&mut Stream>) -> usize { stream.fill() } } mod inline_second { use super::{second::Second, Pin, Stream}; pub fn fill(stream: Pin<&mut Stream>) -> usize { stream.fill() } }

mod owner {
    use super::Pin;

    pub struct Marker;

    impl Marker {
        fn mark(self: Pin<&mut Self>) -> usize { 10 }

        pub fn inner(self: Pin<&mut Self>) -> usize {
            self.mark()
        }
    }

    pub trait Mark {
        fn mark(&self) -> usize;
    }

    impl Mark for Marker {
        fn mark(&self) -> usize { 20 }
    }
}

mod outside {
    use super::{owner::{Mark, Marker}, Pin};

    pub fn mark(marker: Pin<&mut Marker>) -> usize {
        marker.mark()
    }
}

fn main() {
    let mut stream = Stream;
    let a = uses_first::fill(Pin::new(&mut stream));
    let b = uses_second::fill(Pin::new(&mut stream));
    assert_eq!(inline_first::fill(Pin::new(&mut stream)), a);
    assert_eq!(inline_second::fill(Pin::new(&mut stream)), b);
    println!("{} {}", a, b);
    let mut marker = owner::Marker;
    let inner = Pin::new(&mut marker).inner();
    let outer = outside::mark(Pin::new(&mut marker));
    println!("{} {}", inner, outer);
}
