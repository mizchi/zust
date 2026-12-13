// `(u16::try_from(n).expect(..)).to_le_bytes()` (flate2's gz header) and `Vec::spare_capacity_mut` (flate2's mem)
use std::mem::MaybeUninit;
fn main() {
    let v = vec![1u8; 300];
    let mut header: Vec<u8> = vec![];
    header.extend((u16::try_from(v.len()).expect("too long")).to_le_bytes());
    header.extend(u32::try_from(70000usize).unwrap().to_be_bytes());
    let n = v.len();
    assert_eq!(u32::to_be_bytes(n.try_into().unwrap()), [0, 0, 1, 44]);
    assert_eq!(u16::to_le_bytes(n.try_into().expect("too long")), [44, 1]);
    assert_eq!(f32::to_be_bytes(1.0), [63, 128, 0, 0]);
    println!("{:?}", header);
    let mut out: Vec<u8> = Vec::with_capacity(8);
    out.push(9);
    let spare: &mut [MaybeUninit<u8>] = out.spare_capacity_mut();
    let n = spare.len().min(3);
    for (k, s) in spare[..n].iter_mut().enumerate() {
        s.write(k as u8 + 1);
    }
    unsafe { out.set_len(1 + n) };
    println!("{:?} {}", out, out.capacity() >= 4);
}
