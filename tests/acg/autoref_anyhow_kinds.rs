// anyhow's `anyhow!(error)`: `(&error).anyhow_kind()` takes the kind of a message, an error or a boxed error.

use std::error::Error as StdError;
use std::fmt::{Debug, Display};
mod ah {
    use super::*;
    pub struct Error {
        m: String,
    }
    impl Error {
        pub fn m(&self) -> &str {
            &self.m
        }
    }
    impl Debug for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.m)
        }
    }
    impl<E> From<E> for Error
    where
        E: StdError + Send + Sync + 'static,
    {
        fn from(e: E) -> Self {
            Error { m: format!("std {e}") }
        }
    }
    pub struct Adhoc;
    pub trait AdhocKind: Sized {
        #[inline]
        fn anyhow_kind(&self) -> Adhoc {
            Adhoc
        }
    }
    impl<T> AdhocKind for &T where T: ?Sized + Display + Debug + Send + Sync + 'static {}
    impl Adhoc {
        #[cold]
        pub fn new<M>(self, m: M) -> Error
        where
            M: Display + Debug + Send + Sync + 'static,
        {
            Error {
                m: format!("adhoc {m}"),
            }
        }
    }
    pub struct Trait;
    pub trait TraitKind: Sized {
        #[inline]
        fn anyhow_kind(&self) -> Trait {
            Trait
        }
    }
    impl<E> TraitKind for E where E: Into<Error> {}
    impl Trait {
        #[cold]
        pub fn new<E>(self, error: E) -> Error
        where
            E: Into<Error>,
        {
            error.into()
        }
    }
    pub struct Boxed;
    pub trait BoxedKind: Sized {
        fn anyhow_kind(&self) -> Boxed {
            Boxed
        }
    }
    impl BoxedKind for Box<dyn StdError + Send + Sync> {}
    impl Boxed {
        pub fn new(self, e: Box<dyn StdError + Send + Sync>) -> Error {
            Error {
                m: format!("boxed {e}"),
            }
        }
    }
}
macro_rules! anyhow {
    ($err:expr $(,)?) => {{
        use ah::{AdhocKind, BoxedKind, TraitKind};
        let error = match $err {
            error => (&error).anyhow_kind().new(error),
        };
        error
    }};
}
fn c(s: &str) -> ah::Error {
    anyhow!(s.to_string())
}
fn d(s: &str) -> Result<u8, ah::Error> {
    s.parse::<u8>().map_err(|e| anyhow!(e.to_string()))
}
fn e(s: &str) -> Result<u8, ah::Error> {
    s.parse::<u8>().map_err(|e| anyhow!(e))
}
fn f(b: Box<dyn StdError + Send + Sync>) -> ah::Error {
    anyhow!(b)
}
fn g(s: &'static str) -> ah::Error {
    anyhow!(s)
}
fn main() {
    println!(
        "{} {:?} {:?} {} {}",
        c("a").m(),
        d("x"),
        e("y"),
        f("q".into()).m(),
        g("z").m()
    );
}
