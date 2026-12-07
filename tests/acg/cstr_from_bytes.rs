// CStr::from_bytes_with_nul / from_bytes_until_nul with std's errors, `<&CStr>::default()`, and std's Debug of a C
// string: ASCII bytes as escape_ascii writes them, chars of valid UTF-8 as escape_debug does, other bytes as \xNN
// (proc-macro2's tests/test.rs builds literals of `CStr::from_bytes_with_nul(b"aA\0")`)
use std::ffi::CStr;
fn first() {
    let a = CStr::from_bytes_with_nul(b"aA\0").unwrap();
    println!("{:?} {:?}", a, a.to_bytes());
    let e1 = CStr::from_bytes_with_nul(b"a\0b\0").unwrap_err();
    let e2 = CStr::from_bytes_with_nul(b"ab").unwrap_err();
    println!("{:?} | {} | {:?} | {}", e1, e1, e2, e2);
    let d = <&CStr>::default();
    println!("{:?} {}", d, d.is_empty());
    println!("{:?}", CStr::from_bytes_until_nul(b"xy\0zz").map(|c| c.to_bytes()));
    more();
}
fn more() {
    use std::ffi::CString;
    let c = CString::new("t\tq\"\u{e9}").unwrap();
    println!("{:?} {:?}", c, c.as_c_str());
    println!("{}", CStr::from_bytes_with_nul(b"\0").unwrap() == <&CStr>::default());
    let p = c.as_ptr();
    let borrowed = unsafe { CStr::from_ptr(p) };
    let boxed = c.clone().into_boxed_c_str();
    assert!(borrowed.as_ptr() == p);
    assert!(c.as_c_str().as_ptr() == p);
    assert_eq!(boxed.as_ref(), borrowed);
    assert!(c"abc" < borrowed);
    let mut map = std::collections::HashMap::<&CStr, u8>::new();
    map.insert(borrowed, 7);
    assert_eq!(map.get(boxed.as_ref()), Some(&7));
}
fn errors() {
    use std::error::Error;
    fn describe<E: Error>(e: E) -> String {
        e.to_string()
    }
    let e = CStr::from_bytes_with_nul(b"a\0b\0").unwrap_err();
    let b: Box<dyn Error> = Box::new(CStr::from_bytes_until_nul(b"zz").unwrap_err());
    println!("{} | {}", describe(e), b);
}

fn main() {
    first();
    errors();
    for b in [&b"\x01\x7f\x1b\0"[..], b"\xe2\x80\x8b\0", b"\xc3\xa9\xe2\x9d\xa4\0", b"\xf0\x9f\x98\x80\0", b"\\\"'\t\r\n\0", b"\xcc\x81\0", b"\xed\xa0\x80\0"] {
        println!("{:?}", CStr::from_bytes_with_nul(b).unwrap());
    }
}
