// #316: a std trait's method or a number's conversion as a value (untrusted's `.map(u64::from)`): `.map(From::from)`,
// `.map(ToString::to_string)`, `.map(Into::into)`, `.map(ToOwned::to_owned)`, and a fn pointer of `u64::from`
fn ap<A, B>(a: A, f: impl Fn(A) -> B) -> B {
    f(a)
}

fn main() {
    let v: Vec<u64> = [1u32, 2].iter().copied().map(u64::from).collect();
    let w: Vec<u64> = [3u32, 4].into_iter().map(From::from).collect();
    let s: Vec<String> = [5, 6].iter().map(ToString::to_string).collect();
    let o: Option<u64> = Some(7u8).map(Into::into);
    let y: Vec<Vec<u8>> = vec![&[1u8][..]].into_iter().map(ToOwned::to_owned).collect();
    let f: fn(u32) -> u64 = u64::from;
    let c: String = ap("q", ToString::to_string);
    println!("{:?} {:?} {:?} {:?} {:?} {} {}", v, w, s, o, y, f(9), c);
}
