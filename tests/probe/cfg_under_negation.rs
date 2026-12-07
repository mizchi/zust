fn enabled() -> bool {
    if !(cfg!(all()) && cfg!(any())) {
        return !(cfg!(any()));
    }
    false
}

fn main() {
    assert!(enabled());
    println!("enabled");
}
