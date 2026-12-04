// A definition of `Write` and an import of fmt's, each in its own scope.
use std::fmt::Write;
mod a {
    pub struct Write(pub u8);
    pub fn mk() -> Write {
        Write(3)
    }
}
mod b {
    pub trait Write {
        fn write(&self) -> u8;
    }
    impl Write for u8 {
        fn write(&self) -> u8 {
            *self + 1
        }
    }
    pub fn local() -> String {
        use std::fmt::Write;
        let mut s = String::new();
        write!(s, "{}", 5).unwrap();
        struct W(String);
        impl Write for W {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                self.0.push_str(s);
                self.0.push('!');
                Ok(())
            }
        }
        let mut w = W(String::new());
        write!(w, "{}", s).unwrap();
        w.0
    }
}
struct Up(String);
impl Write for Up {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.push_str(&s.to_uppercase());
        Ok(())
    }
}
fn inner() -> u8 {
    struct Write(u8);
    let w = Write(9);
    w.0
}
fn main() {
    spaced::check();
    let mut u = Up(String::new());
    write!(u, "ab{}", 1).unwrap();
    println!("{} {} {} {} {}", u.0, a::mk().0, b::Write::write(&4u8), b::local(), inner());
}


mod spaced {
    struct Sink(String);

    impl std::fmt ::Write for Sink {
        fn write_str(&mut self, value: &str) -> std::fmt::Result {
            self.0.push_str(value);
            Ok(())
        }
    }

    pub fn check() {
        let mut sink = Sink(String::new());
        std::fmt ::Write::write_str(&mut sink, "text").unwrap();
        assert_eq!(sink.0, "text");
    }
}
