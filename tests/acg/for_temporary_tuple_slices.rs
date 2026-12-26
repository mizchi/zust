fn main() {
    for (params, results) in [
        (&[][..], &[42_u32][..]),
        (&[12_u32][..], &[][..]),
    ] {
        println!("{:?} {:?}", params, results);
    }
}
