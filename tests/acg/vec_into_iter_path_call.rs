// `Vec::into_iter(v)` as a path call (cexpr's `concat_str`): the vector's IntoIter by value, then `concat` of
// vectors and of strings
fn main() {
    let v = vec![vec![1u8, 2], vec![3]];
    let first = vec![0u8];
    let s = Vec::into_iter(v).fold(first, |mut s, e| {
        Vec::extend_from_slice(&mut s, Vec::<u8>::as_slice(&e));
        s
    });
    println!("{:?}", s);
    let w: Vec<Vec<u8>> = vec![vec![4], vec![5, 6]];
    let c = w.concat();
    println!("{:?} {}", c, c.len());
    let names = vec!["a".to_string(), "b".to_string()];
    println!("{}", names.concat());
}
