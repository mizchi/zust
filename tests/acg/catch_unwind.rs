// `panic::catch_unwind(f)` of an f that does not panic: f's value, as `Ok` (proc-macro2's fallback.rs
// `from_str_checked`). zustc does not unwind: a panic in f would end the process
use std::panic;

fn parse(s: &str) -> Result<i32, String> {
    s.parse::<i32>().map_err(|e| e.to_string())
}

fn checked(s: &str) -> Result<i32, String> {
    match panic::catch_unwind(|| parse(s)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e),
        Err(_panic) => Err(String::from("panicked")),
    }
}

fn main() {
    println!("{:?} {:?}", checked("42"), checked("x"));
    let v = vec![String::from("a"), String::from("b")];
    let n = std::panic::catch_unwind(move || v.concat()).unwrap();
    println!("{}", n);
    println!("{}", panic::catch_unwind(|| 7).is_ok());
}
