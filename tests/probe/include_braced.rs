include! {"include_part.inc"}
include! { concat!("include_", "second.inc") }
fn main() {
    println!("{} {}", part(), second());
}
