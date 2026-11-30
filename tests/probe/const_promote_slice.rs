// A const of a slice reference type (`const NUMS: &[u32] = &[..]`) returned as `&'static` (#433): its elements are
// static data, and so are the strings of a `&[&str]` and the inner slices of a `&[&[i32]]`. openssl-probe's
// `candidate_cert_dirs` returns an iterator over such a const
use std::path::Path;

const NUMS: &[u32] = &[10, 20, 30, 40];
const DIRS: &[&str] = &["/etc/ssl", "/usr/lib/ssl", "/usr/local/ssl"];
const NESTED: &[&[i32]] = &[&[1, 2], &[3]];
const PAIRS: &[(&str, u32)] = &[("one", 1), ("two", 2)];
const OPT: Option<&str> = Some("opt");
const NAMES: [&str; 3] = ["x", "yy", "zzz"];
const FILL: &[u16] = &[7; 3];

fn nums() -> &'static [u32] {
    NUMS
}
fn dirs() -> &'static [&'static str] {
    DIRS
}
fn nested() -> &'static [&'static [i32]] {
    NESTED
}
fn pairs() -> &'static [(&'static str, u32)] {
    PAIRS
}
fn opt() -> &'static Option<&'static str> {
    &OPT
}
fn names() -> &'static [&'static str; 3] {
    &NAMES
}
fn name1() -> &'static &'static str {
    &NAMES[1]
}
fn fill() -> &'static [u16] {
    FILL
}
fn candidates() -> impl Iterator<Item = &'static Path> {
    DIRS.iter().map(|s| Path::new(*s)).filter(|p| p.as_os_str().len() > 8)
}
fn clobber(n: u64) -> u64 {
    let x = [n; 32];
    x.iter().sum()
}

fn main() {
    let (n, d, ne, p) = (nums(), dirs(), nested(), pairs());
    let (o, na, n1, f) = (opt(), names(), name1(), fill());
    let it = candidates();
    println!("{}", clobber(2));
    println!("{:?} {} {:?}", n, d.len(), d);
    println!("{:?} {:?} {:?}", ne, p, o);
    println!("{:?} {} {:?}", na, n1, f);
    for c in it {
        println!("{}", c.display());
    }
}
