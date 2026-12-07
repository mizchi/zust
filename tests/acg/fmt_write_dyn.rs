use std::fmt::{self, Arguments, Write};

struct Writer(String);

impl Write for Writer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.push_str(text);
        Ok(())
    }

    fn write_fmt(&mut self, args: Arguments<'_>) -> fmt::Result {
        self.0.push('>');
        fmt::write(self, args)
    }
}

fn write_line(writer: &mut dyn Write) -> fmt::Result {
    write!(writer, "value={}", 7)?;
    writer.write_fmt(format_args!(":{}", 8))?;
    writeln!(writer, "!")
}

fn main() {
    let mut plain = String::new();
    write_line(&mut plain).unwrap();
    print!("{plain}");

    let mut custom = Writer(String::new());
    write_line(&mut custom).unwrap();
    print!("{}", custom.0);
}
