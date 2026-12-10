use std::collections::{BinaryHeap, HashSet};
fn main() {
    let w: Vec<u16> = "héllo".encode_utf16().collect();
    println!("{:?}", String::from_utf16(&w));
    println!("{}", String::from_utf16_lossy(&[0x68, 0xD800, 0x69]));
    println!("{}", String::from_utf16(&[0xD800]).is_err());
    let mut v = [1i16, 2, 3, 4, 5];
    if let Some(t) = v.last_chunk_mut::<2>() { t[0] = 40; }
    println!("{:?} {:?} {:?}", v, v.first_chunk::<2>(), v.last_chunk::<3>());
    let mut hs: HashSet<u32> = HashSet::new();
    hs.reserve(10);
    hs.insert(3);
    println!("{}", hs.len());
    println!("{:?}", [1, 2, 3, 4].iter().rfind(|&&x| x % 2 == 1));
    let mut e = vec![1u16, 2, 3];
    e.extend_from_within(1..);
    println!("{e:?}");
    let h = BinaryHeap::from_iter([3, 1, 4, 1, 5]);
    println!("{:?}", h.into_sorted_vec());
    let a: i16 = -5;
    let b: Result<u8, _> = a.try_into();
    let c: u32 = 7i16.try_into().unwrap();
    println!("{} {}", b.is_err(), c);
}
