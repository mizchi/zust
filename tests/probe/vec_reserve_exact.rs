fn main() {
    let mut v = vec![12u32];
    v.reserve_exact(16);
    let cap = v.capacity();
    v.reserve_exact(1);
    assert_eq!(v.capacity(), cap);
    assert!(cap >= 17);
    v.push(23);
    println!("{} {}", v[0], v[1]);

    let mut text = String::from("abc");
    text.reserve_exact(16);
    assert!(text.capacity() >= 19);
    println!("{}", text);

    let mut z = Vec::<()>::new();
    z.reserve_exact(17);
    assert!(z.capacity() >= 17);
    z.push(());
    assert_eq!(z.len(), 1);
}
