// std::io's Stdout / Stderr and their locks as io::Write, and IsTerminal
use std::io::{self, IsTerminal, Write};

fn emit<W: Write>(w: &mut W, s: &str) -> io::Result<()> {
    w.write_all(s.as_bytes())?;
    w.flush()
}

fn term<T: IsTerminal>(t: &T) -> bool {
    t.is_terminal()
}

fn main() -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(b"bytes to stdout\n")?;
    emit(&mut out, "generic stdout\n")?;
    {
        let mut l = out.lock();
        l.write_all(b"locked\n")?;
        writeln!(l, "fmt {}", 1)?;
        emit(&mut l, "generic lock\n")?;
    }
    let n = out.write(b"abc\n")?;
    println!("wrote {}", n);
    let mut err = io::stderr();
    err.write_all(b"to stderr\n")?;
    writeln!(err, "err {}", 2)?;
    emit(&mut err, "generic stderr\n")?;
    let mut el = io::stderr().lock();
    el.write_all(b"stderr lock\n")?;
    writeln!(el, "lock {}", 3)?;
    el.flush()?;
    drop(el);
    let d: &mut dyn Write = &mut out;
    d.write_all(b"dyn\n")?;
    let f = std::fs::File::open("/dev/null")?;
    println!("{} {}", f.is_terminal(), term(&f));
    io::stdout().flush()?;
    Ok(())
}
