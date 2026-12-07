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

trait PinNames {
    fn get_mut(self: Pin<&mut Self>) -> u8;
    fn as_mut(self: Pin<&mut Self>) -> u8;
}

impl PinNames for Box<u8> {
    fn get_mut(self: Pin<&mut Self>) -> u8 {
        99
    }

    fn as_mut(self: Pin<&mut Self>) -> u8 {
        17
    }
}

trait PinArgument {
    fn select(self: Pin<&mut Self>, argument: ()) -> u8;
}

impl PinArgument for Box<u8> {
    fn select(self: Pin<&mut Self>, _: ()) -> u8 {
        **self.get_mut()
    }
}

fn main() {
    use primary::{Work, Worker, Wrapper};

    let worker: Box<dyn Worker> = Box::new(7u8);
    let mut wrapper = Wrapper(worker);
    println!("{}", Pin::new(&mut wrapper).work());

    let mut value = Box::new(7u8);
    let slot: &mut Box<u8> = Pin::new(&mut value).get_mut();
    **slot += 1;
    let selected: u8 = Pin::new(&mut value).as_mut();
    println!("{} {}", *value, selected);

    let mut original = Box::new(11u8);
    let mut replacement = Box::new(22u8);
    let mut receiver = Pin::new(&mut original);
    let result = receiver.select({
        receiver = Pin::new(&mut replacement);
    });
    println!("{} {}", result, **receiver.get_mut());
}
