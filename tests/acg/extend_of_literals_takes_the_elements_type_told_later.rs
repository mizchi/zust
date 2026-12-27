// `d.extend(iter::repeat(0).take(n))` of a `Vec` whose element nothing has told yet: the literal's type is the
// element's, as a later use says ("expected `*mut u8`, found `*mut i32`" before; font-kit's freetype.rs)
unsafe fn fill(p: *mut u8, n: usize) -> usize {
    unsafe { *p = 7 };
    n - 1
}

fn first(p: &mut [u8]) {
    p[0] = 9;
}

fn main() {
    let mut d = vec![];
    loop {
        d.extend(std::iter::repeat(0).take(4));
        let n = unsafe { fill(d.as_mut_ptr(), 4) };
        if n < 4 {
            break;
        }
    }
    println!("{:?} {}", d, std::mem::size_of_val(&d[0]));
    let mut d = vec![];
    d.extend(vec![0; 3]);
    first(&mut d);
    println!("{:?}", d);
    let mut d = vec![];
    d.extend([1, 2]);
    d.extend(&[3, 4]);
    d.push(5u16);
    println!("{:?} {}", d, std::mem::size_of_val(&d[0]));
    let mut d = vec![];
    d.extend(std::iter::repeat(0.5).take(2));
    d.push(1f32);
    println!("{:?} {}", d, std::mem::size_of_val(&d[0]));
    let mut d = vec![];
    d.extend([1, 2]);
    d.extend(vec![3u8]);
    println!("{:?} {}", d, std::mem::size_of_val(&d[0]));
    // (nothing tells: an i32)
    let mut d = vec![];
    d.extend(std::iter::once(1));
    println!("{:?} {}", d, std::mem::size_of_val(&d[0]));
    // (items by `&mut` are the element, not what they point to)
    let mut w = vec![1, 2];
    let mut refs = vec![];
    refs.extend(&mut w);
    *refs[1] += 10u8;
    println!("{:?} {}", w, std::mem::size_of_val(&w[0]));
}
