// `Box::pin` spelled spaced and with a turbofish selects the prelude helper
fn main() {
    let b = Box :: pin(5);
    let c = Box::<u8>::pin(3);
    println!("{} {}", *b, *c);
}
