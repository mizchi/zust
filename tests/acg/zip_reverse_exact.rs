fn main() {
    let a = [1, 2, 3];
    let b = [4, 5, 6];
    let v: Vec<_> = a.iter().zip(b.iter()).rev().collect();
    println!("{v:?}");

    let mut z = [1, 2, 3, 4].iter().zip([5, 6, 7].iter());
    println!(
        "{:?} {:?} {:?} {:?}",
        z.next(),
        z.next_back(),
        z.next_back(),
        z.next_back()
    );
    let v: Vec<_> = (0..2).zip(5..10).rev().collect();
    println!("{v:?}");
}
