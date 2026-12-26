// A name that a pattern binds, in an `if let`, a `let .. else` or a match arm, beside an import of std's of that
// name in a module whose items are renamed (env_logger's `if let Some(fmt) = built.custom_format { fmt }` in its
// fmt module, which has `use std::{fmt, io, mem};` and `pub(crate) type FormatFn = ..`): the local, not std::fmt
// ("no variant named `fmt` in `std`" before), while `fmt::Result` is still std's
mod fmt {
    use std::{fmt, io, mem};

    pub type FormatFn = Box<dyn Fn(u8) -> io::Result<u8>>;

    #[derive(Default)]
    pub struct Builder {
        pub custom_format: Option<FormatFn>,
        built: bool,
    }

    impl Builder {
        pub fn build(&mut self) -> FormatFn {
            assert!(!self.built, "attempt to re-use consumed builder");
            let built = mem::replace(self, Self { built: true, ..Default::default() });
            if let Some(fmt) = built.custom_format {
                fmt
            } else {
                Box::new(|n| Ok(n))
            }
        }
    }

    pub fn or_else(o: Option<FormatFn>) -> FormatFn {
        let Some(fmt) = o else { return Box::new(|n| Ok(n + 1)) };
        fmt
    }

    pub fn arms(o: Option<(FormatFn, u8)>) -> u8 {
        match o {
            Some((fmt, 0)) => fmt(10).unwrap(),
            Some((fmt, k)) if k > 1 => {
                fmt(k).unwrap()
            }
            _ => 0,
        }
    }

    impl fmt::Debug for Builder {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "Builder({})", self.built)
        }
    }
}

fn main() {
    let mut b = fmt::Builder::default();
    let first = b.build();
    let mut c = fmt::Builder::default();
    c.custom_format = Some(Box::new(|n| Ok(n * 2)));
    let second = c.build();
    println!("{} {} {:?}", first(3).unwrap(), second(3).unwrap(), b);
    println!("{} {}", fmt::or_else(None)(3).unwrap(), fmt::or_else(Some(Box::new(|n| Ok(n * 3))))(3).unwrap());
    let twice: fmt::FormatFn = Box::new(|n| Ok(n * 2));
    let thrice: fmt::FormatFn = Box::new(|n| Ok(n * 3));
    println!("{} {} {}", fmt::arms(Some((twice, 0))), fmt::arms(Some((thrice, 4))), fmt::arms(None));
}
