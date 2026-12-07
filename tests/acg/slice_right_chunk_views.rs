fn from_right(data: &[u8]) -> (&[u8], &[[u8; 2]]) {
    data.as_rchunks::<2>()
}

fn main() {
    let data = [1, 2, 3, 4, 5];
    println!("{:?}", from_right(&data));
    println!("{:?}", from_right(&data[1..]));
    println!("{:?}", from_right(&data[..1]));
    println!("{:?}", from_right(&[]));
    let zero_sized = [(); 5];
    let (prefix, pairs) = zero_sized.as_rchunks::<2>();
    println!("{} {}", prefix.len(), pairs.len());

    let mut data = [1, 2, 3, 4, 5];
    let (prefix, pairs) = data.as_rchunks_mut::<2>();
    prefix[0] = 10;
    pairs[0][0] = 20;
    pairs[1][1] = 50;
    println!("{:?}", data);
}
