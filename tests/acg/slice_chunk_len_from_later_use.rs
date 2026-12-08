// The length of `first_chunk` / `split_first_chunk` / `split_last_chunk`'s array from a later use
// (twox-hash's `while let Some((chunk, rest)) = remaining.split_first_chunk() { u64::from_ne_bytes(*chunk) .. }`)
fn lanes(mut remaining: &[u8]) -> (u64, usize) {
    let mut acc = 0u64;
    while let Some((chunk, rest)) = remaining.split_first_chunk() {
        acc = acc.wrapping_add(u64::from_ne_bytes(*chunk).to_le());
        remaining = rest;
    }
    (acc, remaining.len())
}

fn head(v: &[u8]) -> u32 {
    match v.first_chunk() {
        Some(c) => u32::from_le_bytes(*c),
        None => 0,
    }
}

fn tail(v: &Vec<u8>) -> (usize, u16) {
    if let Some((rest, last)) = v.split_last_chunk() {
        return (rest.len(), u16::from_be_bytes(*last));
    }
    (0, 0)
}

fn main() {
    let v: Vec<u8> = (1..=20).collect();
    println!("{:?}", lanes(&v));
    println!("{}", head(&v));
    println!("{:?}", tail(&v));
    println!("{:?} {:?}", v.split_first_chunk::<3>().map(|(c, r)| (*c, r.len())), v[..2].first_chunk::<4>());
    println!("{:?}", v.split_last_chunk::<2>().map(|(r, c)| (r.len(), *c)));
}
