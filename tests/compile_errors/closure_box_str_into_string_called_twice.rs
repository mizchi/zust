fn main() {
    let old: Box<str> = "x".into();
    let f = || old.into_string();
    let _ = f();
    let _ = f();
}
