use std::pin::Pin;

struct OptGuard<'a, T>(Pin<&'a mut Option<T>>, bool);

impl<'a, T> OptGuard<'a, T> {
    fn new(pin: Pin<&'a mut Option<T>>) -> Self {
        Self(pin, false)
    }

    fn guard_mut(&mut self) -> (Option<Pin<&mut T>>, &mut bool) {
        (self.0.as_mut().as_pin_mut(), &mut self.1)
    }
}

impl<T> Drop for OptGuard<'_, T> {
    fn drop(&mut self) {
        if self.1 {
            self.0.set(None);
        }
    }
}

struct Dispatcher<T> {
    body_rx: Pin<Box<Option<T>>>,
    closed: bool,
}

impl<T: AsRef<str>> Dispatcher<T> {
    fn drive(&mut self) -> usize {
        let mut received = 0;
        loop {
            if self.closed {
                return received;
            } else if self.body_rx.is_none() {
                self.closed = true;
            } else {
                if let (Some(body), clear) = OptGuard::new(self.body_rx.as_mut()).guard_mut() {
                    received += body.as_ref().get_ref().as_ref().len();
                    *clear = true;
                    continue;
                }
            }
        }
    }
}

fn main() {
    let mut dispatcher = Dispatcher { body_rx: Box::pin(Some(String::from("body"))), closed: false };
    assert_eq!(dispatcher.drive(), 4);
}
