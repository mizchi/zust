// `.chain([..])` / `.zip([..])` with an array or a Vec written as the argument: the argument's owning iterator,
// over its own elements, whose literals take the receiver's item type (x509-cert's `split`)
fn find(s: &str, b: u8) -> impl '_ + Iterator<Item = usize> {
    (0..s.len()).filter(move |i| s.as_bytes()[*i] == b).filter(|i| {
        let x = i.checked_sub(2).map(|i| s.as_bytes()[i]).unwrap_or_default();
        let y = i.checked_sub(1).map(|i| s.as_bytes()[i]).unwrap_or_default();
        y != b'\\' || x == b'\\'
    })
}

fn split(s: &str, b: u8) -> impl '_ + Iterator<Item = &'_ str> {
    let mut prev = 0;
    find(s, b).chain([s.len()]).map(move |i| {
        let x = &s[prev..i];
        prev = i + 1;
        x
    })
}

fn ends(n: usize) -> impl Iterator<Item = usize> {
    (0..n).zip([n, n + 1]).map(|(a, b)| a + b)
}

fn main() {
    println!("{:?}", split("a,b\\,c,d", b',').collect::<Vec<_>>());
    println!("{:?}", ends(3).collect::<Vec<_>>());
    let v: Vec<u64> = (0..2u64).chain(vec![9]).chain([4, 5]).collect();
    let w: Vec<(u8, i64)> = (1..3u8).zip([10, 20]).collect();
    let x: Vec<u16> = std::iter::once(1u16).chain(Some(3)).chain([7; 2]).collect();
    let y: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).chain([String::from("c")]).collect();
    let z: i32 = [1, 2].into_iter().zip([3, 4]).map(|(a, b)| a * b).sum();
    let it = (0..3usize).chain([7]);
    println!("{:?} {:?} {:?} {:?} {} {}", v, w, x, y, z, it.count());
}
