use std::pin::Pin;

mod primary {
    use std::pin::Pin;

    pub trait Work: Unpin {
        fn work(self: Pin<&mut Self>) -> u8;
    }

    impl<T: Work + ?Sized> Work for Box<T> {
        fn work(mut self: Pin<&mut Self>) -> u8 {
            Pin::new(&mut **self).work() + 1
        }
    }

    pub trait Worker: Work {}
    impl<T: Work> Worker for T {}

    impl Work for u8 {
        fn work(self: Pin<&mut Self>) -> u8 {
            *self.get_mut()
        }
    }

    pub struct Wrapper<T>(pub T);

    impl<T: Work> Work for Wrapper<T> {
        fn work(mut self: Pin<&mut Self>) -> u8 {
            Pin::new(&mut self.0).work()
        }
    }
}

mod secondary {
    use std::pin::Pin;

    pub trait Other: Unpin {
        fn work(self: Pin<&mut Self>) -> u8;
    }

    impl<T: Other + ?Sized> Other for Box<T> {
        fn work(self: Pin<&mut Self>) -> u8 {
            100
        }
    }
}

fn main() {
    use primary::{Work, Worker, Wrapper};

    let worker: Box<dyn Worker> = Box::new(7u8);
    let mut wrapper = Wrapper(worker);
    println!("{}", Pin::new(&mut wrapper).work());
}
