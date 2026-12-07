use std::error::Error;
fn main() {
    let _: fn(u32) -> Box<dyn Error> = Box::from;
}
