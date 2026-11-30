// `copy_within` of a slice, an array and a Vec, by any range, overlapping either way (miniz_oxide's
// `out_slice.copy_within(source_pos..=source_pos + 3, out_pos)`)
fn main() {
    let mut a = [1u8, 2, 3, 4, 5, 6, 7, 8];
    a.copy_within(0..=3, 4);
    println!("{:?}", a);
    let s: &mut [u8] = &mut a;
    s.copy_within(2..6, 0);
    println!("{:?}", s);
    s.copy_within(..3, 5);
    println!("{:?}", s);
    s.copy_within(5.., 1);
    println!("{:?}", s);
    let mut v = vec![10i32, 20, 30, 40, 50];
    v.copy_within(1..4, 2);
    println!("{:?}", v);
    v.copy_within(.., 0);
    v[..].copy_within(3..=3, 0);
    println!("{:?}", v);
}
