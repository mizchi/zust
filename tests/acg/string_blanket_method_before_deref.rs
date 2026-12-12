mod parser {
    pub struct Event(u8);
    pub trait Receiver {
        fn newline(&mut self, span: u8, error: &mut u8);
    }
    impl<F: FnMut(Event)> Receiver for F {
        fn newline(&mut self, span: u8, _: &mut u8) {
            self(Event(span));
        }
    }
    pub fn parse() -> u8 {
        let mut value = 0;
        let mut receiver = |event: Event| {
            value = event.0;
        };
        receiver.newline(1, &mut 0);
        value
    }
}

mod writer {
    pub trait Writer: std::fmt::Write {
        fn newline(&mut self) -> std::fmt::Result {
            self.write_char('\n')
        }
    }
    impl<W: std::fmt::Write> Writer for W {}
}

fn main() {
    use writer::Writer as _;
    let mut text = String::new();
    text.newline().unwrap();
    assert_eq!(text, "\n");
    assert_eq!(parser::parse(), 1);
}
