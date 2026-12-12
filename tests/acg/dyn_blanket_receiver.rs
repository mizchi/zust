use std::fmt;

trait WriteDocument: fmt::Write {
    fn separator(&mut self) -> fmt::Result {
        self.write_char('.')
    }
}

impl<W: fmt::Write> WriteDocument for W {}

trait Mark: fmt::Write {
    fn mark(&mut self) -> fmt::Result {
        self.write_char('!')
    }
}

impl<W: fmt::Write + ?Sized> Mark for W {}

fn write(mut writer: &mut dyn fmt::Write) -> fmt::Result {
    writer.separator()?;
    writer.mark()?;
    writer.write_char('?')
}

fn main() {
    let mut text = String::new();
    write(&mut text).unwrap();
    println!("{text}");
}
