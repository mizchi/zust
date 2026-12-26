// Forms of typed-path, env_logger, whoami and signal-hook that rustc accepts:
// - two impls of one trait for OsStr and str, which are two types in Rust (typed-path's AsRef<Path<T>>)
// - `&self.buf.borrow()` of an Rc<RefCell<_>> where only another module imports std's Borrow (env_logger)
// - a module named fmt whose locals are named fmt too (env_logger's fmt module)
// - an `impl Into<Cow<'static, str>>` given to io::Error::new, and `Option<&[u8]> == Some(&[u8; 2])` (whoami)
// - `w.wake()` of an `Arc<dyn Wake>` beside `impl<W: AsFd + ..> Wake for W` (signal-hook)
mod typed {
    use std::ffi::OsStr;
    use std::marker::PhantomData;
    pub trait Encoding {
        fn label() -> &'static str;
    }
    pub struct Unix;
    impl Encoding for Unix {
        fn label() -> &'static str {
            "unix"
        }
    }
    #[repr(transparent)]
    pub struct Path<T: Encoding> {
        _e: PhantomData<T>,
        inner: [u8],
    }
    impl<T: Encoding> Path<T> {
        pub fn new<S: AsRef<[u8]> + ?Sized>(s: &S) -> &Self {
            unsafe { &*(s.as_ref() as *const [u8] as *const Path<T>) }
        }
        pub fn len(&self) -> usize {
            self.inner.len()
        }
    }
    impl<T: Encoding> AsRef<Path<T>> for OsStr {
        fn as_ref(&self) -> &Path<T> {
            Path::new(self.as_encoded_bytes())
        }
    }
    impl<T: Encoding> AsRef<Path<T>> for str {
        fn as_ref(&self) -> &Path<T> {
            Path::new(self.as_bytes())
        }
    }
    pub fn lens() -> String {
        let p: &Path<Unix> = OsStr::new("abc").as_ref();
        let q: &Path<Unix> = "de".as_ref();
        format!("{} {} {}", p.len(), q.len(), Unix::label())
    }
}

mod other {
    use std::borrow::Borrow;
    pub fn len(s: &String) -> usize {
        let x: &str = s.borrow();
        x.len()
    }
}

mod writer {
    pub struct Buffer(pub Vec<u8>);
    pub struct Writer;
    impl Writer {
        pub fn print(&self, buf: &Buffer) -> usize {
            buf.0.len()
        }
        pub fn buffer(&self) -> Buffer {
            Buffer(vec![1, 2, 3])
        }
    }
}

mod logger {
    use super::writer::{Buffer, Writer};
    use std::cell::RefCell;
    use std::rc::Rc;
    pub struct Formatter {
        buf: Rc<RefCell<Buffer>>,
    }
    impl Formatter {
        pub fn new(w: &Writer) -> Self {
            Formatter { buf: Rc::new(RefCell::new(w.buffer())) }
        }
        pub fn print(&self, w: &Writer) -> usize {
            w.print(&self.buf.borrow())
        }
        pub fn clear(&mut self) {
            self.buf.borrow_mut().0.clear();
        }
    }
}

mod fmt {
    use std::{fmt, io};
    pub type FormatFn = Box<dyn Fn(&mut String) -> io::Result<()>>;
    pub struct Built {
        pub custom_format: Option<FormatFn>,
        pub n: u8,
    }
    impl fmt::Debug for Built {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "Built({})", self.n)
        }
    }
    pub fn build(b: Built) -> FormatFn {
        if let Some(fmt) = b.custom_format {
            fmt
        } else {
            Box::new(|s: &mut String| {
                s.push('d');
                Ok(())
            })
        }
    }
    pub fn a(x: Option<u8>) -> u8 {
        let fmt = x.unwrap_or(1);
        fmt + 1
    }
    pub fn c(x: Option<u8>) -> u8 {
        match x {
            Some(fmt) => fmt,
            None => 0,
        }
    }
    pub fn d(x: Option<u8>) -> u8 {
        x.map(|fmt| fmt * 2).unwrap_or(0)
    }
}

mod who {
    use std::borrow::Cow;
    pub fn invalid(message: impl Into<Cow<'static, str>>) -> std::io::Error {
        let message = message.into();
        std::io::Error::new(std::io::ErrorKind::InvalidData, message)
    }
    pub fn eq(s: &str, lang: [u8; 2]) -> bool {
        let mut it = s.split('-');
        let l = it.next().map(|s| s.as_bytes());
        l == Some(&lang)
    }
}

mod wake {
    use std::fmt::Debug;
    use std::os::fd::{AsFd, AsRawFd};
    use std::sync::Arc;
    pub trait Wake: Debug + Send + Sync {
        fn wake(&self) -> i32;
    }
    impl<W: AsFd + Debug + Send + Sync> Wake for W {
        fn wake(&self) -> i32 {
            self.as_fd().as_raw_fd()
        }
    }
    pub fn woke() -> bool {
        let f = std::fs::File::open("/dev/null").unwrap();
        let w: Arc<dyn Wake> = Arc::new(f);
        w.wake() >= 0
    }
}

fn main() {
    println!("{}", typed::lens());
    let w = writer::Writer;
    let mut f = logger::Formatter::new(&w);
    let a = f.print(&w);
    f.clear();
    println!("{} {} {}", a, f.print(&w), other::len(&"ab".to_string()));
    let b = fmt::Built {
        custom_format: Some(Box::new(|s: &mut String| {
            s.push('c');
            Ok(())
        })),
        n: 1,
    };
    println!("{:?}", b);
    let mut s = String::new();
    fmt::build(b)(&mut s).unwrap();
    fmt::build(fmt::Built { custom_format: None, n: 2 })(&mut s).unwrap();
    println!("{} {} {} {}", s, fmt::a(Some(4)), fmt::c(Some(6)), fmt::d(Some(7)));
    let e = who::invalid("bad");
    let g = who::invalid(String::from("worse"));
    println!("{} {} {:?}", e, g, e.kind());
    println!("{} {}", who::eq("en-US", *b"en"), who::eq("de", *b"en"));
    println!("{}", wake::woke());
}
