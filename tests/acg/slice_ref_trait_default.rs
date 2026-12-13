trait Visit<T> {
    fn visit<R>(self, f: impl FnOnce(&mut T) -> R) -> R
    where
        Self: Sized,
    {
        self.run(f)
    }
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R;
}

impl<T> Visit<T> for &mut [T] {
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self[0])
    }
}

impl<T> Visit<T> for (&mut [T], &[T]) {
    fn run<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0[0])
    }
}

fn use_it(data: &mut [u64]) -> u64 {
    data.visit(|x| *x += 1);
    Visit::visit(data, |x| {
        *x += 1;
        *x
    })
}

mod imported {
    pub trait Scan {
        fn scan(self) -> u8 where Self: Sized { 3 }
    }
    impl<T> Scan for &mut [T] {}
}

mod hidden {
    pub trait Scan {
        fn scan(self) -> u8 where Self: Sized { 7 }
    }
    impl<T> Scan for &mut [T] {}
}

use imported::Scan;

fn main() {
    assert_eq!(use_it(&mut [4]), 6);
    let data: &mut [u8] = &mut [0];
    assert_eq!(data.scan(), 3);
}
