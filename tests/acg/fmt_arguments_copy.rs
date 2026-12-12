use std::fmt::{self, Arguments};
use std::io::Write;

fn write_twice<W: Write>(writer: &mut W, args: Arguments<'_>) {
    writer.write_fmt(args).unwrap();
    writer.write_fmt(args).unwrap();
}

struct Writer<'a>(&'a mut String);

impl fmt::Write for Writer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.push_str(text);
        Ok(())
    }
}

fn literal() -> Arguments<'static> {
    format_args!("{{ready}}")
}

fn main() {
    let message = literal();
    assert_eq!(message.as_str(), Some("{ready}"));
    assert_eq!(fmt::format(message), "{ready}");

    for value in 1..=2 {
        let args = if value == 1 {
            format_args!("a{value}")
        } else {
            format_args!("b{value}")
        };
        assert_eq!(args.as_str(), None);

        let mut output = Vec::new();
        write_twice(&mut output, args);
        if value == 1 {
            assert_eq!(output.as_slice(), b"a1a1");
        } else {
            assert_eq!(output.as_slice(), b"b2b2");
        }
    }

    let number = 4;
    let args = { format_args!("{number}") };
    assert_eq!(fmt::format(args), "4");
    assert_eq!(fmt::format(args), "4");

    let mut text = String::new();
    let mut writer = Writer(&mut text);
    fmt::Write::write_fmt(&mut writer, format_args!("number={number}")).unwrap();
    assert_eq!(writer.0.as_str(), "number=4");
}
