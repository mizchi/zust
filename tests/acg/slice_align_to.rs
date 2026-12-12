#[repr(align(16))]
struct Bytes([u8; 34]);

#[repr(align(16))]
struct Triples([[u8; 3]; 14]);

fn view(s: &[u8]) -> (&[u8], &[u32], &[u8]) {
    unsafe { s.align_to() }
}

fn main() {
    let mut bytes = Bytes([0; 34]);
    let (prefix, middle, suffix) = view(&bytes.0[1..30]);
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());

    let triples = Triples([[0; 3]; 14]);
    let (prefix, middle, suffix) = unsafe { triples.0[1..].align_to::<u32>() };
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());

    let odd = unsafe { core::slice::from_raw_parts(bytes.0.as_ptr().add(1) as *const [u8; 2], 6) };
    let (prefix, middle, suffix) = unsafe { odd.align_to::<u32>() };
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());

    let (prefix, middle, suffix) = unsafe { bytes.0[1..30].align_to_mut::<u32>() };
    prefix[0] = 1;
    middle[0] = u32::from_ne_bytes([7; 4]);
    suffix[0] = 2;
    println!("{} {} {}", bytes.0[1], bytes.0[4], bytes.0[28]);

    let (prefix, middle, suffix) = unsafe { bytes.0.align_to::<()>() };
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());
    let (prefix, middle, suffix) = unsafe { [(); 3].align_to::<u32>() };
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());
    let (prefix, middle, suffix) = unsafe { bytes.0[0..0].align_to::<u32>() };
    println!("{} {} {}", prefix.len(), middle.len(), suffix.len());
}
