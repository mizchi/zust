// The methods of str by the path of an alias of str: std's OsStr's (`OsStr::to_os_string`, a value of
// `.map(..)` (inotify), and the path call), a program's `type A = str;` and an alias of it; and a C type's
// associated functions by a qualified path, `<c_int>::max_value()` (wait-timeout), and its constants as numbers
use core::ffi::{c_int, c_uint};
use std::ffi::{OsStr, OsString};

type A = str;
type B = A;

fn names(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsStr::new).map(OsStr::to_os_string).collect()
}

fn os_str() {
    let n: Option<&OsStr> = Some(OsStr::new("abc"));
    let o: Option<OsString> = n.map(OsStr::to_os_string);
    let l = n.map(OsStr::len);
    let e = n.map(OsStr::is_empty);
    let u = n.map(OsStr::to_ascii_uppercase);
    let w = n.map(OsStr::to_owned);
    let s = n.map(OsStr::to_str);
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?}", o, l, e, u, w, s, names(&["x", "yz"]));
    let t = OsStr::new("Hi");
    let a: OsString = OsStr::to_os_string(t);
    let b = OsStr::len(t);
    let c = OsStr::is_ascii(t);
    let d: OsString = OsStr::to_owned(t);
    let f = OsStr::to_ascii_lowercase(t);
    println!("{:?} {} {} {:?} {:?}", a, b, c, d, f);
}

fn aliases() {
    let v = vec!["ab", "cde"];
    let a: Vec<usize> = v.iter().copied().map(A::len).collect();
    let b: Vec<String> = v.iter().copied().map(B::to_uppercase).collect();
    let c = B::trim(" x ");
    let d: String = A::to_owned("q");
    let e = <A>::len("four");
    println!("{:?} {:?} {} {} {}", a, b, c, d, e);
}

fn c_types() {
    let t = 5000u64;
    let a = std::cmp::min(<c_int>::max_value() as u64, t) as c_int;
    let b = <c_int>::from(3u8);
    let c = <c_int>::wrapping_add(c_int::MAX, 2);
    let g = i32::count_ones(c_int::MIN) + u32::count_ones(c_uint::MAX) + c_int::MAX.count_ones();
    let d = <c_uint>::min_value();
    let e = <c_int>::MAX;
    println!("{} {} {} {} {} {}", a, b, c, d, e, g);
}

fn main() {
    os_str();
    aliases();
    c_types();
}
