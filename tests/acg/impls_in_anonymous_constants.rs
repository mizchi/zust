// An impl written in an anonymous constant (a macro's `const _: () = { .. };`, its own block in it) for a type outside it,
// whose associated type is a type of the block and whose trait the block imports.
mod p {
    pub trait SizeEq<S> {
        type C;
    }
    pub trait Tag {
        const T: &'static str;
        fn tag(&self) -> String {
            format!("<{}>", Self::T)
        }
    }
}

struct W<T>(T);
struct V;

macro_rules! local {
    ($name:ident) => {
        #[allow(dead_code)]
        enum $name {
            A(u32),
            B,
        }
    };
}
macro_rules! size_eq {
    (T => $w:ident<T>) => {{
        use crate::p::SizeEq;
        local!(Local);
        impl<T> SizeEq<T> for $w<T> {
            type C = Local;
        }
    }};
}
macro_rules! tag {
    ($t:ty, $s:expr) => {
        const _: () = {
            use crate::p::Tag;
            const NAME: &str = $s;
            impl Tag for $t {
                const T: &'static str = NAME;
            }
        };
    };
}

use p::{SizeEq, Tag};
const _: () = { size_eq!(T => W<T>) };
tag!(V, "v");
tag!(W<u8>, "w");
const _: () = {
    impl std::fmt::Display for V {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("V")
        }
    }
};

fn size<S, D: SizeEq<S>>(_: &S) -> usize {
    std::mem::size_of::<D::C>()
}

fn main() {
    println!("{} {}", size::<u8, W<u8>>(&2), W(1).0);
    println!("{} {} {} {}", V.tag(), W(3u8).tag(), <W<u8> as Tag>::T, V);
}
