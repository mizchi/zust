// `split_at_mut_checked`: the two halves, or None past the end (getrandom's sys_fill_exact)
fn fill(mut buf: &mut [u8], step: usize) -> Option<u32> {
    let mut n = 0;
    while !buf.is_empty() {
        let len = step.min(buf.len());
        let (l, r) = buf.split_at_mut_checked(len)?;
        for x in l.iter_mut() {
            *x = n as u8;
        }
        n += 1;
        buf = r;
    }
    Some(n)
}
fn main() {
    let mut v = [0u8; 7];
    println!("{:?} {:?}", fill(&mut v, 3), v);
    let mut a = [1, 2, 3];
    println!("{:?}", a.split_at_mut_checked(4).is_none());
    if let Some((x, y)) = a.split_at_mut_checked(1) {
        x[0] = 10;
        y[1] = 30;
    }
    println!("{:?} {:?}", a, a.split_at_checked(3));
}
