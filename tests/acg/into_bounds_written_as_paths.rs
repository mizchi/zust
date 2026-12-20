// `Into` bounds written as paths (`impl Into<alloc::string::String>`, `T: Into<std::path::PathBuf>`, jiff's tz
// database names): on an argument, in an iterator's item and on a type parameter
extern crate alloc;
struct Names { v: alloc::vec::Vec<alloc::string::String> }
impl Names {
    fn from_iter(it: impl Iterator<Item = impl Into<alloc::string::String>>) -> Names {
        Names { v: it.map(|n| n.into()).collect() }
    }
    fn from_path(p: impl Into<std::path::PathBuf>) -> std::path::PathBuf {
        p.into()
    }
    fn plain(s: impl Into<alloc::string::String>) -> String {
        s.into()
    }
}
fn main_a() {
    let v: Vec<String> = vec!["a".to_string(), "b".to_string()];
    let n = Names::from_iter(v.into_iter());
    let m = Names::from_iter(["x", "y"].into_iter());
    println!("{:?} {:?}", n.v, m.v);
    println!("{:?}", Names::from_path("/tmp/x"));
    println!("{}", Names::plain("p"));
}
fn plain_b(s: impl Into<alloc::string::String>) -> String { s.into() }
fn nested_b(it: impl Iterator<Item = impl Into<String>>) -> Vec<String> { it.map(|n| n.into()).collect() }
fn plain_d<T: Into<alloc::string::String>>(s: T) -> String { s.into() }
fn imp_d(s: impl Into<alloc::string::String>) -> String { s.into() }
fn plain_e<T: Into<std::path::PathBuf>>(s: T) -> std::path::PathBuf { s.into() }
fn main() {
    main_a();
    println!("{}", plain_b("p"));
    println!("{:?}", nested_b(["x"].into_iter()));
    println!("{} {}", plain_d("a"), imp_d("b"));
    println!("{:?}", plain_e("a"));
}
