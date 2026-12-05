use std::io::{self, Write};

struct Partial(Vec<u8>);
impl Write for Partial {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.is_empty() {
            return Ok(0);
        }
        self.0.push(input[0]);
        Ok(1)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct Tagged(Partial);
impl Write for Tagged {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.0.write(input)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> io::Result<()> {
        self.0.write_all(b"tag ")?;
        self.0.write_fmt(args)
    }
}
fn main() {
    let mut parsed = Partial(Vec::new());
    writeln!(&mut parsed, "{} {}", 4, "ok").unwrap();
    print!("{}", std::str::from_utf8(&parsed.0).unwrap());
    let mut tagged = Tagged(Partial(Vec::new()));
    write!(&mut tagged, "num={}", 4).unwrap();
    println!("{}", std::str::from_utf8(&tagged.0.0).unwrap());
}
