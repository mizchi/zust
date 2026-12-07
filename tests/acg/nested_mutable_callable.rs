fn keep<F: FnMut(&u8) -> bool>(values: Vec<u8>, mut predicate: F) -> Vec<u8> {
    values.into_iter().filter(&mut predicate).collect()
}

fn forward<F: FnMut(&u8) -> bool>(mut predicate: F) -> Vec<u8> {
    keep(vec![1, 2, 3, 4], &mut predicate)
}

fn main() {
    let mut calls = 0u8;
    let accepted = forward(|value: &u8| {
        calls += 1;
        *value % 2 == 0
    });
    println!("{:?} {calls}", accepted);
}
