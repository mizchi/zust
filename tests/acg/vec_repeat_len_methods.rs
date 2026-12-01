// `vec![x; n]` whose length calls a number's methods on a slice's `len()` (miniz_oxide's
// `vec![0; input.len().saturating_mul(2).min(max_output_size)]`): the length is read again from the macro's text
fn f(mut input: &[u8], m: usize) -> Vec<u8> {
    let ret: Vec<u8> = vec![0; input.len().saturating_mul(2).min(m)];
    input = &input[1..];
    let s = "abcd";
    let a = [1u16; 3];
    let w: Vec<u8> = vec![7; s.len().wrapping_add(a.len()).max(input.len())];
    println!("{} {}", w.len(), w[6]);
    ret
}
fn main() {
    println!("{}", f(&[1, 2, 3], 5).len());
    println!("{}", f(&[1, 2], 9).len());
}
