// `let [r, g, b]: &[Vec<u8>; 3] = planes.try_into().unwrap()`: std's `TryFrom<&[T]> for &[T; N]` of elements that are
// not Copy ("expected `_`, found `Vec<u8>`" before; jpeg-decoder's color conversion)
fn interleave(planes: &[Vec<u8>], out: &mut [u8]) {
    let [r, g, b]: &[Vec<u8>; 3] = planes.try_into().unwrap();
    for (((chunk, r), g), b) in out.chunks_exact_mut(3).zip(r.iter()).zip(g.iter()).zip(b.iter()) {
        chunk[0] = *r;
        chunk[1] = *g;
        chunk[2] = *b;
    }
}

fn lens(planes: &[Vec<u8>]) -> usize {
    let [y, cb, cr]: &[_; 3] = planes.try_into().unwrap();
    y.len() * 100 + cb.len() * 10 + cr.len()
}

fn main() {
    let planes = vec![vec![1u8, 2], vec![3, 4], vec![5, 6]];
    let mut out = [0u8; 6];
    interleave(&planes, &mut out);
    println!("{:?} {}", out, lens(&planes));
    let two: Result<&[Vec<u8>; 2], _> = planes.as_slice().try_into();
    println!("{}", two.is_err());
    let [first, ..]: &[_; 3] = planes[..].try_into().unwrap();
    println!("{:?}", first);
}
