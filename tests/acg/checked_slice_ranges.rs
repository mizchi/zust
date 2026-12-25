fn read(bytes: &[u8]) -> Option<u16> {
    let pair = bytes.strip_prefix(b"\x01")?.get(..2)?;
    Some(u16::from_le_bytes(pair.try_into().ok()?))
}

fn main() {
    let mut hits = 0;
    let mut row = |i: usize| {
        hits += 1;
        i..i + 2
    };
    let mut v = vec![10, 20, 30];
    let mut out = vec![0, 0];
    for (o, x) in out.iter_mut().zip(&v[row(1)]) {
        *o |= x;
    }
    println!("{:?} {}", out, hits);
    let part = &mut v[{
        hits += 1;
        0..2
    }];
    part[0] += 1;
    println!("{:?} {}", v, hits);
    println!("{:?} {:?} {:?}", read(&[1, 2, 3]), read(&[1]), read(&[2, 3]));
}
