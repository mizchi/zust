// #512 review: `as_mut()` of a `&mut Box<[T]>` is the Box's `&mut [T]`; a char range written with spaces
fn main() {
    let mut boxed: Box<[u8]> = vec![1, 2, 3].into_boxed_slice();
    let r = &mut boxed;
    let s: &mut [u8] = r.as_mut();
    s[0] = 9;
    println!("{:?}", boxed);
    let mut out = String::new();
    for c in 'a' ..= 'e' {
        out.push(c);
    }
    for c in 'x' .. 'z' {
        out.push(c);
    }
    println!("{}", out);
}
