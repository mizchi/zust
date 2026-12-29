use std::env::VarError;
use std::ffi::OsString;
use std::io::SeekFrom;

// std's enums' one-field variants as functions: proptest's `static_map(any::<u64>(), SeekFrom::Start)` and
// `static_map(osstring_invalid_string().boxed(), VarError::NotUnicode)`
fn map<A, B>(a: A, f: fn(A) -> B) -> B {
    f(a)
}

fn main() {
    let s = map(5u64, SeekFrom::Start);
    let e = map(-3i64, SeekFrom::End);
    let c: Vec<SeekFrom> = vec![1i64, -1].into_iter().map(SeekFrom::Current).collect();
    let v = map(OsString::from("x"), VarError::NotUnicode);
    println!("{s:?} {e:?} {c:?} {v:?}");
}
