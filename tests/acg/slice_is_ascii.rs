// `[u8]::is_ascii` of a slice, an array, a Vec and a range of one (data-encoding).
fn f(output: &mut [u8], n: usize) -> bool {
    output[0] = b'a';
    debug_assert!(output[..1].is_ascii());
    output[n..].is_ascii() && output.is_ascii()
}
struct W(Vec<u8>);
impl W {
    fn ok(&self) -> bool { self.0.is_ascii() }
}
fn main() {
    let mut v: Vec<u8> = vec![1, 2, 200];
    let s: &[u8] = &[65, 66];
    let a = [0x80u8, 1];
    println!("{} {} {} {} {}", v.is_ascii(), s.is_ascii(), a.is_ascii(), f(&mut v, 1), f(&mut [1, 2, 3], 0));
    let e: &[u8] = &[];
    let mut out = Vec::with_capacity(2);
    out.push(b'x');
    println!("{} {} {} {}", e.is_ascii(), "añ".as_bytes().is_ascii(), W(vec![1, 127]).ok(), out.is_ascii());
    println!("{} {} {}", b'a'.is_ascii(), 'é'.is_ascii(), "abc".is_ascii());
}
