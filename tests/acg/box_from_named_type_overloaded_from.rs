// `Box::<str>::from(s)` / `Box::<[u8]>::from(b)` as the argument of a type's `from` where the type has several
// `From` impls (jiff-core's SmallStr): the Box's type is the one the path writes, though the argument's expected
// type is not known from the call. A `_` written in it (`Box::<_>::from("x")`) is the expected type's
struct Small {
    kind: Kind,
}

enum Kind {
    Static(&'static str),
    Heap(Box<str>),
    Bytes(Box<[u8]>),
}

impl From<&'static str> for Small {
    fn from(s: &'static str) -> Small {
        Small { kind: Kind::Static(s) }
    }
}

impl From<Box<str>> for Small {
    fn from(s: Box<str>) -> Small {
        Small { kind: Kind::Heap(s) }
    }
}

impl From<Box<[u8]>> for Small {
    fn from(b: Box<[u8]>) -> Small {
        Small { kind: Kind::Bytes(b) }
    }
}

impl Small {
    fn new(s: &str) -> Small {
        Small::from(std::boxed::Box::<str>::from(s))
    }

    fn describe(&self) -> String {
        match &self.kind {
            Kind::Static(s) => format!("static {s}"),
            Kind::Heap(s) => format!("heap {s}"),
            Kind::Bytes(b) => format!("bytes {b:?}"),
        }
    }
}

fn main() {
    let owned = String::from("on the heap");
    println!("{}", Small::new(&owned).describe());
    println!("{}", Small::from("literal").describe());
    println!("{}", Small::from(Box::<[u8]>::from(&b"ab"[..])).describe());
    let s = Small::new("x");
    println!("{}", s.describe());
    let inferred: Box<str> = Box::<_>::from("inferred");
    println!("{}", Small::from(inferred).describe());
}
