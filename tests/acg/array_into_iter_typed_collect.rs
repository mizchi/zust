fn main() {
    let direct: Vec<u8> = [200, 1].into_iter().collect();
    let array = [200, 1];
    let bound: Vec<u8> = array.into_iter().collect();
    let pairs: Vec<(u8, i16)> = [(200, -300), (1, 2)].into_iter().collect();
    let mapped: Vec<u8> = [200, 1].into_iter().map(|x| x).collect();
    assert_eq!(bound, direct);
    assert_eq!(mapped, direct);
    println!("{:?} {:?}", direct, pairs);
}
