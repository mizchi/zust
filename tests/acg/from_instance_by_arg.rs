// `Formatter::from(e)` of a type with `From<&A> for Formatter<KA>` and `From<&B> for Formatter<KB>`: the impl the
// argument's type picks (regex-syntax's error.rs)
use std::fmt;
mod ast {
    pub struct Error { pub kind: ErrorKind }
    #[derive(Debug)]
    pub enum ErrorKind { Nest }
    impl std::fmt::Display for ErrorKind {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "ast {:?}", self) }
    }
}
mod hir {
    pub struct Error { pub kind: ErrorKind }
    #[derive(Debug)]
    pub enum ErrorKind { Utf8 }
    impl std::fmt::Display for ErrorKind {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "hir {:?}", self) }
    }
    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { crate::Formatter::from(self).fmt(f) }
    }
}
struct Formatter<'e, E> { err: &'e E }
impl<'e> From<&'e ast::Error> for Formatter<'e, ast::ErrorKind> {
    fn from(e: &'e ast::Error) -> Self { Formatter { err: &e.kind } }
}
impl<'e> From<&'e hir::Error> for Formatter<'e, hir::ErrorKind> {
    fn from(e: &'e hir::Error) -> Self { Formatter { err: &e.kind } }
}
impl<'e, E: fmt::Display> fmt::Display for Formatter<'e, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "error: {}", self.err) }
}
impl fmt::Display for ast::Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { Formatter::from(self).fmt(f) }
}
fn main() {
    println!("{}", ast::Error { kind: ast::ErrorKind::Nest });
    println!("{}", hir::Error { kind: hir::ErrorKind::Utf8 });
}
