fn main() {
    let mut v = vec![1u8, 2, 3, 4, 5];
    let unused: &[u8] = &[9, 8];
    v.drain(..2);
    v.splice(..0, unused.iter().copied());
    println!("{:?}", v);
    let r: Vec<u8> = v.splice(1..=2, [7u8]).collect();
    println!("{:?} {:?}", v, r);
    let r: Vec<u8> = v.splice(3.., std::iter::empty()).collect();
    println!("{:?} {:?}", v, r);
    let r: Vec<u8> = v.splice(.., vec![0u8; 2]).collect();
    println!("{:?} {:?}", v, r);
    let r: Vec<u8> = v.splice(1..1, [5u8, 6]).collect();
    println!("{:?} {:?}", v, r);
}
