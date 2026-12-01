struct S(i32);

impl Drop for S {
    fn drop(&mut self) { println!("drop S({})", self.0); }
}

fn consume(take: bool) {
    let pair = (S(1), S(2));
    match pair {
        (x, _) if take => drop(x),
        (y, z) => println!("fallback {} {}", y.0, z.0),
    }
    println!("end {take}");
}

fn main() {
    consume(false);
    consume(true);
}
