// Reparse assertion messages at their original positions, including
// nested closures and a condition with a comma inside type arguments.
fn check<T, U>(_: T, _: U) -> bool { true }

fn verify(items: &[u32], valid: &[u32]) {
    assert!(
        check::<u32, char>(1, '猫'),
        "bad {}",
        items.iter().find(|arg| !valid.iter().any(|v| &v == arg)).unwrap()
    );
    assert_eq!(valid.len(), items.len(), "{}", valid.iter().find(|x| **x > 4).unwrap());
    assert_ne!(items.len(), 0, "{}", items.iter().find(|x| **x == 0).unwrap());
}

fn main() {
    verify(&[1, 2], &[2, 1]);
    println!("ok");
}
