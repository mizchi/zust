// A program that names nothing else of the iterators `Vec::splice` is made of
fn main() {
    let mut v = vec![1u32, 2, 3];
    v.splice(..1, [5, 6]);
    assert!(v[1] == 6 && v[2] == 2);
}
