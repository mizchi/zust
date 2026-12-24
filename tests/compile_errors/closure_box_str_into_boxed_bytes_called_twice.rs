fn main() {
    let old: Box<str> = "x".into();
    let f = || old.into_boxed_bytes();
    let _ = f();
    let _ = f();
}
