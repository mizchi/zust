// Shapes from wgpu-hal, codespan-reporting, hashbrown, libloading and naga: a
// `#[cfg(..)]` off `if let` with a struct pattern, `trim_*_matches` with a char
// slice, `copy_from_nonoverlapping` from a shared reference, NulError as an
// Error source, and braced const arguments (a module type's associated const,
// one through `crate::`, and one in a nested fn's return type).
use std::error::Error;
use std::ffi::CString;

mod m {
    pub struct V;
    impl V {
        pub const MAX: usize = 4;
    }
}

pub struct W;
impl W {
    pub const MAX: usize = 2;
}

enum T {
    A { raw: u32 },
    B,
}

struct S {
    t: T,
    v: u32,
}

impl S {
    fn f(&mut self) -> u32 {
        #[cfg(any())]
        if let T::A { raw, .. } = self.t {
            println!("{raw}");
        }
        let mut dst = 0u32;
        unsafe { (&mut dst as *mut u32).copy_from_nonoverlapping(&self.v, 1) };
        dst
    }
}

#[derive(Debug)]
enum E {
    C { source: std::ffi::NulError },
}

impl std::fmt::Display for E {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "loading")
    }
}

impl Error for E {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match *self {
            E::C { ref source } => Some(source),
        }
    }
}

struct A<X, const N: usize>([X; N]);

fn sum(a: A<u8, { m::V::MAX }>) -> u32 {
    a.0.iter().map(|&b| b as u32).sum()
}

fn nested() -> u32 {
    fn h<F: Copy>(x: F) -> Result<A<F, { m::V::MAX }>, ()>
    where
        F: Default,
    {
        Ok(A([x; 4]))
    }
    fn o(x: u8) -> Option<A<u8, { crate::W::MAX }>> {
        Some(A([x; 2]))
    }
    let a = h(3u8).unwrap();
    sum(a) + o(5).map_or(0, |a| a.0.iter().map(|&b| b as u32).sum())
}

fn main() {
    let mut s = S { t: T::B, v: 9 };
    if let T::A { raw } = (T::A { raw: 7 }) {
        println!("{raw}");
    }
    println!("{} {}", s.f(), matches!(s.t, T::B));
    let ends = ['\n', '\r'];
    println!("{:?}", "ab\r\n".trim_end_matches(ends.as_ref()));
    println!("{:?}", "\nab\r\n".trim_matches(&ends[..]));
    println!("{:?}", "\r\nab".trim_start_matches(&['\r', '\n'][..]));
    let e = E::C { source: CString::new(&b"a\0b"[..]).unwrap_err() };
    println!("{} / {}", e, e.source().unwrap());
    println!("{}", nested());
}
