// A closure's result error given by another arm (`Err(Error::unsupported(..))`), with a `?` on another error type
// that converts into it by From (darling's `Ok(inner.require_path_only()?)`, a `syn::Error` into `darling::Error`).
// A `?` alone still gives the result its error (`Ok(f(n)? + f(n + 1)?)`).
#[derive(Debug)]
struct Error(String);
impl Error {
    fn unsupported(s: &str) -> Error {
        Error(s.to_string())
    }
}
#[derive(Debug)]
struct SynErr;
impl From<SynErr> for Error {
    fn from(_: SynErr) -> Error {
        Error("syn".into())
    }
}
enum Nested {
    Meta(String),
    Lit(u8),
}
fn path_only(s: &String) -> Result<&String, SynErr> {
    if s.is_empty() { Err(SynErr) } else { Ok(s) }
}
struct Acc {
    errs: Vec<Error>,
}
impl Acc {
    fn handle<T>(&mut self, r: Result<T, Error>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.errs.push(e);
                None
            }
        }
    }
}
fn from_list(nested: &[Nested]) -> Vec<String> {
    let items = nested.iter().map(|item| match *item {
        Nested::Meta(ref inner) => Ok(path_only(inner)?),
        Nested::Lit(_) => Err(Error::unsupported("expression")),
    });
    let mut errors = Acc { errs: vec![] };
    let list = items.filter_map(|item| errors.handle(item)).cloned().collect();
    println!("{:?}", errors.errs);
    list
}
#[derive(Debug)]
struct Other;
fn f(n: u8) -> Result<u8, Other> {
    if n > 0 { Ok(n) } else { Err(Other) }
}
fn main() {
    println!("{:?}", from_list(&[Nested::Meta("a".into()), Nested::Lit(1), Nested::Meta(String::new())]));
    let g = |n: u8| Ok(f(n)? + f(n + 1)?);
    let h = |n: u8| {
        let x = f(n)?;
        Ok(x * 2)
    };
    let r: Vec<Result<u8, Other>> = vec![g(1), g(0), h(3)];
    println!("{:?}", r);
}
