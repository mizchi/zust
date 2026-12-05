use std::fmt::{self, Write};

struct Writer<'a>(&'a mut String);

impl Write for Writer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.push_str(text);
        Ok(())
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        self.0.push_str("dropped");
    }
}

fn writer(output: &mut String) -> Writer<'_> {
    Writer(output)
}

fn main() {
    let mut output = String::new();
    writeln!(writer(&mut output), "hello").unwrap();
    println!("{:?}", output);
    let mut kept = String::new();
    let mut destination = writer(&mut kept);
    writeln!(destination, "one").unwrap();
    writeln!(destination, "two").unwrap();
    drop(destination);
    println!("{:?}", kept);
}
