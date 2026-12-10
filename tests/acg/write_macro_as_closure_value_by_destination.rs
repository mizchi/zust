// `write!` as the value of a closure that nothing else types: its type is what
// the destination's writer returns (`io::Result<()>` of an `io::Write`, as in
// codespan-reporting's renderer; `fmt::Result` of a `String`)
use std::fmt::Write as _;
use std::io::Write;

#[derive(Debug)]
enum Error {
    Io(std::io::Error),
    Fmt(std::fmt::Error),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<std::fmt::Error> for Error {
    fn from(e: std::fmt::Error) -> Self {
        Error::Fmt(e)
    }
}

struct Chars {
    top: char,
}

struct Renderer<'w, 'c> {
    w: &'w mut dyn Write,
    chars: &'c Chars,
}

impl<'c> Renderer<'_, 'c> {
    fn chars(&self) -> &'c Chars {
        self.chars
    }

    fn caret(&mut self, n: usize) -> Result<(), Error> {
        for _ in 0..2 {
            (0..n).try_for_each(|_| write!(self, "{}", self.chars().top))?;
        }
        writeln!(self)?;
        Ok(())
    }
}

impl Write for Renderer<'_, '_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.w.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

fn digits(s: &mut String) -> Result<(), Error> {
    (0..4).try_for_each(|i| write!(s, "{i}"))?;
    Ok(())
}

fn main() {
    let mut out = std::io::stdout();
    let chars = Chars { top: '^' };
    let mut r = Renderer { w: &mut out, chars: &chars };
    r.caret(3).unwrap();
    let mut s = String::new();
    digits(&mut s).unwrap();
    println!("{s}");
    if let Err(e) = Err::<(), Error>(Error::Fmt(std::fmt::Error)) {
        println!("{e:?}");
    }
    if let Err(Error::Io(e)) = Err::<(), Error>(std::io::Error::other("x").into()) {
        println!("{e}");
    }
}
