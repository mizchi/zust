fn main() {
    let mut pinned = Box::pin(21i32);
    println!("{}", *pinned);
    pinned = Box::new(27i32).into();
    println!("{}", *pinned);
}
