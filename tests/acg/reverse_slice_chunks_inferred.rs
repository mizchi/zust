fn main() {
    let mut values = [1u16, 2, 3, 4, 5];
    let mut chunks = values.rchunks(2);
    let mut exact = values.rchunks_exact(2);
    println!("{:?} {:?}", chunks.next(), exact.next_back());
    values.rchunks_mut(2).next().unwrap()[0] = 40;
    values.rchunks_exact_mut(2).next_back().unwrap()[0] = 20;
    println!("{values:?}");
}
