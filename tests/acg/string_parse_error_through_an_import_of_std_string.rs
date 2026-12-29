// `string::ParseError` through an import of std's `string` module is std's alias of Infallible: by `use std::string;`,
// and by a facade's re-export of it from a macro (proptest's std_facade `pub use ::std::string;`), beside the crate's
// own `mod string`. The crate's own `string::ParseError`, imported directly or through a re-export, stays its struct.
macro_rules! multiplex {
    ($($std: path),*) => { $( pub use $std; )* };
}

pub mod string {
    #[derive(Debug)]
    pub struct ParseError(pub u8);
    pub struct Other;
}

mod std_facade {
    multiplex! { ::std::string::String, ::std::string }
}

mod own_facade {
    pub use crate::string;
}

pub trait Tr {
    fn n() -> u8;
}

macro_rules! uninhabited {
    ($typ: ty; $val: expr; $n: expr) => {
        impl $crate::Tr for $typ {
            fn n() -> u8 {
                let _: Self = $val;
                $n
            }
        }
    };
}

mod by_facade {
    use crate::std_facade::string;
    uninhabited!(Option<string::ParseError>; None; 7);
    uninhabited!(Result<u8, string::ParseError>; Ok(1); 8);
    pub fn parse(s: &str) -> Result<string::String, string::ParseError> {
        s.parse()
    }
}

mod by_std {
    use std::string;
    pub fn none() -> Option<string::ParseError> {
        None
    }
}

mod by_own {
    use crate::string;
    pub fn f(x: string::ParseError) -> u8 {
        x.0
    }
}

mod by_own_facade {
    use crate::own_facade::string;
    pub fn g(x: string::ParseError) -> u8 {
        x.0 + 1
    }
}

fn main() {
    let _ = string::Other;
    println!("{} {}", <Option<std::string::ParseError> as Tr>::n(), <Result<u8, std::string::ParseError> as Tr>::n());
    println!("{:?} {}", by_facade::parse("abc"), by_std::none().is_none());
    let (a, b) = (by_own::f(string::ParseError(3)), by_own_facade::g(string::ParseError(4)));
    println!("{} {} {:?}", a, b, string::ParseError(5));
}
