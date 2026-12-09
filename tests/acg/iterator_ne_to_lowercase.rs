// `Iterator::ne`, the negation of `eq` (nom's `compare_no_case`: `a.to_lowercase().ne(b.to_lowercase())`), beside
// `PartialEq::ne` of values that are no iterators
fn main() {
    let a = 'A';
    let b = 'a';
    println!("{} {}", a.to_lowercase().ne(b.to_lowercase()), 'x'.to_lowercase().ne('y'.to_lowercase()));
    let v = [1, 2, 3];
    let w = vec![1, 2, 4];
    println!("{} {} {}", v.iter().ne(w.iter()), v.iter().ne(v.iter()), v.iter().eq(w.iter()));
    let pos = "aBc".chars().zip("abd".chars()).position(|(x, y)| x.to_lowercase().ne(y.to_lowercase()));
    println!("{:?}", pos);
    println!("{} {}", 1.ne(&2), "a".ne("a"));
}
