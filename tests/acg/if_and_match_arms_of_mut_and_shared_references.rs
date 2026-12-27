// if/else and match arms of `&mut T` and `&T`: both are `&T` (rustc's coercion of the arms to their common type,
// the `&mut` ones reborrowed as shared), in either order; an empty array's `as_slice()` in one arm, its element
// the other arm's, and `&[][..]` a slice (rav1e's `let ac = if .. { luma_ac(..) } else { [].as_slice() }`)

fn fill(buf: &mut [i16; 4]) -> &mut [i16] {
    buf[0] = 7;
    &mut buf[..2]
}

fn pick<'a>(flag: bool, a: &'a mut [u8], b: &'a [u8]) -> &'a [u8] {
    let r = if flag { b } else { a[0] += 1; a };
    r
}

fn main() {
    let mut data = [0i16; 4];
    for flag in [true, false] {
        let ac = if flag { fill(&mut data) } else { [].as_slice() };
        println!("{:?} {}", ac, ac.len());
        let ad = if flag { fill(&mut data) } else { &[][..] };
        println!("{:?}", ad);
    }
    let e: &[i16] = &[3, 4];
    let mut d2 = [1i16, 2, 5];
    let mut d3 = [8i16, 9];
    for k in 0..3 {
        let r = match k {
            0 => &mut d2[..],
            1 => e,
            _ => &mut d3[1..],
        };
        println!("{} {:?}", r.len(), r);
    }
    let mut v = [9u8, 1];
    let s = [5u8, 6];
    println!("{:?}", pick(true, &mut v, &s));
    println!("{:?}", pick(false, &mut v, &s));
    let mut x = 5;
    let y = 6;
    for flag in [true, false] {
        let r = if flag { &mut x } else { &y };
        println!("{}", *r + 1);
    }
}
