fn main() {
    let a: Result<i32, &str> = Ok(42);
    let b: Result<i32, &str> = Ok(7);
    println!(
        "{} {}",
        a.map_err(|e| panic!("{}", e)).unwrap(),
        b.map_err(|_| unreachable!()).expect("unreachable")
    );
}
