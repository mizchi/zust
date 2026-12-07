struct Failure(u8);

impl Drop for Failure {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn result(n: u8) -> Result<String, Failure> {
    if n % 2 == 0 { Ok(format!("item {n}")) } else { Err(Failure(n)) }
}

fn flatten_once() -> impl Iterator {
    Some(()).iter().flat_map(|_| std::iter::once(()))
}

fn main() {
    let mut merged = [1u8, 2, 3, 4, 5].into_iter().flat_map(result);
    println!("{:?}", merged.next());
    println!("{:?}", merged.next());
    drop(merged);
    let nested = vec![result(7), result(8), result(9), result(10)];
    let found: Vec<String> = nested.into_iter().flatten().collect();
    println!("{:?}", found);
    let old_flat: Vec<u8> = [Some(4u8), None, Some(9)].into_iter().flatten().collect();
    println!("{:?}", old_flat);
    println!("{}", flatten_once().count());
}
