// The arguments of a panic's or an assertion's message have the types that inference tells, as `println!`'s
fn largest(v: &[u16], at: Option<u8>) -> u16 {
    assert!(!v.is_empty(), "{} {}", v.len(), at.map_or(0, |x| x));
    debug_assert!(v.len() < 9, "{:?}", v.iter().fold(0, |a, b| a + *b));
    assert_eq!(v.len() % 2, 0, "{}", if at.is_none() { 1 } else { at.unwrap() });
    assert_ne!(v.len(), 6, "{:?} {n}", [0; 2].map(|x: u8| x), n = at.map_or(0, |x| x) as u32 + 1);
    match v.iter().max() {
        Some(x) => *x,
        None => unreachable!("{}", v.iter().zip([1, 2].iter()).map(|(a, b)| a * b).sum::<u16>()),
    }
}
fn even(n: Option<i8>) -> i8 {
    let Some(n) = n.filter(|n| n % 2 == 0) else { panic!("{:>1$}", -n.map_or(0, |x| x), 4) };
    n
}

fn main() {
    println!("{}", largest(&[3, 8, 5, 1], Some(4)));
    println!("{}", even(Some(6)));
    let v = vec![4u16, 7];
    let worst = Some(-3i8);
    assert!(
        v.len() == 2,
        "{} {} {:?}",
        worst.map_or(0, |x| x - 1),
        {
            let mut n = 0;
            for x in &v {
                n += *x;
            }
            n
        },
        v.iter().position(|x| *x == 7),
    );
}
