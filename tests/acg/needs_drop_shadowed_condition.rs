fn needs_drop<T>() -> bool {
    println!("nd");
    false
}
fn main() {
    if needs_drop::<String>() {
        println!("yes")
    } else {
        println!("no")
    }
}
