//! The std io shapes of is_terminal_polyfill and anstream: IsTerminal / io::Write implemented for std's streams
//! and their locks, a sealed trait over them, and an adapter that writes `fmt::Arguments` through `fmt::write`

mod sealed {
    pub trait Sealed {}
}

pub trait IsTerminal: sealed::Sealed {
    fn is_terminal(&self) -> bool;
}

macro_rules! impls {
    ($($t:ty),*) => {
        $(
            impl sealed::Sealed for $t {}
            impl IsTerminal for $t {
                #[inline]
                fn is_terminal(&self) -> bool {
                    std::io::IsTerminal::is_terminal(self)
                }
            }
        )*
    };
}

impls!(
    std::fs::File,
    std::io::Stdin,
    std::io::StdinLock<'_>,
    std::io::Stdout,
    std::io::StdoutLock<'_>,
    std::io::Stderr,
    std::io::StderrLock<'_>
);

pub trait RawStream: std::io::Write + IsTerminal {}

impl RawStream for std::io::Stdout {}
impl RawStream for std::io::StdoutLock<'_> {}
impl RawStream for std::io::Stderr {}
impl RawStream for std::io::StderrLock<'_> {}
impl RawStream for std::fs::File {}

pub struct AutoStream<S: RawStream> {
    raw: S,
}

impl<S: RawStream> AutoStream<S> {
    pub fn new(raw: S) -> Self {
        AutoStream { raw }
    }
    pub fn is_terminal(&self) -> bool {
        self.raw.is_terminal()
    }
}

impl<S: RawStream> std::io::Write for AutoStream<S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.raw.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.raw.flush()
    }
}

pub fn stdout() -> AutoStream<std::io::Stdout> {
    AutoStream::new(std::io::stdout())
}

pub fn stderr() -> AutoStream<std::io::Stderr> {
    AutoStream::new(std::io::stderr())
}

pub fn locked() -> (AutoStream<std::io::StdoutLock<'static>>, AutoStream<std::io::StderrLock<'static>>) {
    (AutoStream::new(std::io::stdout().lock()), AutoStream::new(std::io::stderr().lock()))
}

struct Adapter<W>
where
    W: FnMut(&[u8]) -> std::io::Result<()>,
{
    writer: W,
    error: std::io::Result<()>,
}

impl<W> std::fmt::Write for Adapter<W>
where
    W: FnMut(&[u8]) -> std::io::Result<()>,
{
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        match (self.writer)(s.as_bytes()) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.error = Err(e);
                Err(std::fmt::Error)
            }
        }
    }
}

impl<W> Adapter<W>
where
    W: FnMut(&[u8]) -> std::io::Result<()>,
{
    fn write_fmt(mut self, fmt: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        match std::fmt::write(&mut self, fmt) {
            Ok(()) => Ok(()),
            Err(..) => self.error,
        }
    }
}

pub fn print_to<S: RawStream>(s: &mut S, n: u32) -> std::io::Result<()> {
    let a = Adapter { writer: |b: &[u8]| s.write_all(b), error: Ok(()) };
    a.write_fmt(format_args!("n = {}\n", n))
}
