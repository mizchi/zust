// `T::from` as a fn value (not called): the From impl its argument fits, std's reflexive `From<T> for T`, or the one
// it takes by a coercion (`&String` as `&str`)
use std::ffi::OsString;
use std::path::PathBuf;
#[derive(Debug, Clone, PartialEq)]
struct Foo(i32);
#[derive(Debug)]
struct Bar(i32);
impl From<i32> for Bar {
    fn from(x: i32) -> Bar { Bar(x) }
}
fn apply<F: Fn(Foo) -> Foo>(f: F) -> Foo { f(Foo(3)) }
fn main() {
    let args: Vec<String> = vec!["a".into(), "bc".into()];
    let mut out: Vec<OsString> = Vec::new();
    out.extend(args.clone().into_iter().map(OsString::from));
    let s: Vec<String> = args.clone().into_iter().map(String::from).collect();
    let p: Vec<PathBuf> = args.clone().into_iter().map(PathBuf::from).collect();
    let q: Vec<OsString> = args.iter().map(OsString::from).collect();
    println!("{:?} {:?} {:?} {:?}", out, s, p, q);
    let it = args.clone().into_iter().map(String::from);
    let mut o: Vec<String> = Vec::new();
    o.extend(it);
    let lens: Vec<String> = args.iter().map(|s| s.as_str()).map(String::from).map(|s| s.len()).map(|n| n.to_string()).collect();
    let chars: Vec<String> = "xy".chars().map(String::from).collect();
    let f: fn(String) -> String = String::from;
    let g: fn(u8) -> u8 = u8::from;
    println!("{:?} {:?} {:?} {} {}", o, lens, chars, f("z".to_string()), g(7));
    let v: Vec<Foo> = vec![Foo(1), Foo(2)].into_iter().map(Foo::from).collect();
    let w: Vec<Bar> = vec![Bar(1)].into_iter().map(Bar::from).chain(vec![2].into_iter().map(Bar::from)).collect();
    let n: Vec<u64> = vec![1u32, 2].into_iter().map(u64::from).collect();
    println!("{:?} {:?} {:?} {:?}", v, w, n, apply(Foo::from));
}
