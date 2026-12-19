#[rustversion::since(1.85)]
fn enabled() -> u32 {
    42
}

#[rustversion::before(1.85)]
fn enabled() -> u32 {
    1
}

fn main() {
    assert_eq!(enabled(), 42);
}
