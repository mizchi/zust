// A macro body's own bindings named in a format string, `{n}`: the hygiene's rename of the binding reaches the
// captured name too (socket2's impl_debug!).
use std::fmt;

macro_rules! impl_debug {
    ($type: path, $( $(#[$target: meta])* $libc: ident :: $flag: ident ),+ $(,)*) => {
        impl fmt::Debug for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let string = match self.0 {
                    $(
                        $(#[$target])*
                        $libc :: $flag => stringify!($flag),
                    )+
                    n => return write!(f, "{n}"),
                };
                f.write_str(string)
            }
        }
    };
}
mod k {
    pub const A: i32 = 1;
    pub const B: i32 = 2;
}
struct D(i32);
impl_debug!(D, k::A, #[cfg(not(target_os = "wasi"))] k::B);

macro_rules! arm {
    ($v: expr) => {
        match $v {
            1 => String::from("one"),
            n => format!("{n}"),
        }
    };
}
macro_rules! shown {
    ($v: expr) => {{
        let n = $v;
        let w = 5;
        let p = 2;
        println!("{n} {n:>3} {0} {n:?} {{n}} {n:w$} {x:.p$} {x:>w$.p$}", n + 1, x = 1.5f32);
        format!("{n}\u{41}{n:#x}")
    }};
}
// (the caller's `n` is not the body's: the argument keeps the caller's, the format string names the body's)
macro_rules! both {
    ($v: expr) => {{
        let n = 10;
        format!("{n} {}", $v)
    }};
}
macro_rules! checked {
    ($v: expr) => {{
        let n = $v;
        assert!(n > 0, "not positive: {n}");
        assert_eq!(n, n, "differs: {n}");
        n
    }};
}

fn main() {
    println!("{:?} {:?} {:?} {}", D(1), D(2), D(7), arm!(9));
    println!("{}", arm!(1));
    let s = shown!(4);
    println!("{s}");
    let n = 3;
    println!("{} {n}", both!(n + 1));
    println!("{}", checked!(6));
}
