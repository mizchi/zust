// A range of a range, `v[a..][..n]`, as a method's receiver or a place (aho-corasick's
// `dfa.trans[sid..][..stride].iter_mut()`)
fn main() {
    let mut v: Vec<u32> = (0..12).collect();
    let (sid, stride) = (4, 3);
    for next in v[sid..][..stride].iter_mut() {
        *next *= 10;
    }
    println!("{:?}", v);
    let s = &v[2..][1..4];
    println!("{:?} {}", s, v[6..][..2].len());
    v[8..][..2].copy_from_slice(&[7, 7]);
    let a = [1u8, 2, 3, 4, 5];
    println!("{:?} {:?} {}", v, &a[1..][..2], a[..4][2..].iter().sum::<u8>());
}
