use std::time::Duration;
fn main() {
    let mut delay = Duration::new(1, 750_000_000);
    delay /= 2;
    delay *= 4;
    println!("{}", delay.as_millis());
}
