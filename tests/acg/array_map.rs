// `[T; N]::map`: by value, in order, with a const-generic length and with elements that own memory
fn f<const N: usize>(a: [u8; N]) -> [u32; N] {
    a.map(|x| x as u32 * 2)
}
fn main() {
    let a = [1u8, 2, 3].map(|x| x + 1);
    let mut n = 0;
    let s = [String::from("a"), String::from("bc")].map(|s| {
        n += 1;
        s.len() + n
    });
    let w = ["x", "yz"].map(String::from);
    println!("{:?} {:?} {:?} {:?}", a, f([4u8, 5]), s, w);
}
