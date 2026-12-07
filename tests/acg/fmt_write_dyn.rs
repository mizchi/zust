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

fn write_bytes(writer: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(writer, "bytes={}", 9)
}

fn main() {
    let mut plain = String::new();
    write_line(&mut plain).unwrap();
    print!("{plain}");

    let mut custom = Writer(String::new());
    write_line(&mut custom).unwrap();
    print!("{}", custom.0);

    let mut bytes = Vec::new();
    write_bytes(&mut bytes).unwrap();
    print!("{}", std::str::from_utf8(&bytes).unwrap());
}
