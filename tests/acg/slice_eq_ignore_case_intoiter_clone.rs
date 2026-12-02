// `[u8]::eq_ignore_ascii_case` (chrono's scan.rs), and a `vec::IntoIter`'s clone of the elements not taken yet,
// directly and through an `I: Iterator + Clone` bound (chrono's `DelayedFormat` items)
fn twice<I: Iterator<Item = String> + Clone>(it: I) -> Vec<String> {
    let c = it.clone();
    it.chain(c).collect()
}
fn main() {
    let s: &[u8] = b"GMT";
    let v = b"gmt".to_vec();
    println!("{} {} {} {}", s.eq_ignore_ascii_case(b"gmt"), v.eq_ignore_ascii_case(b"GMX"), "AbC".eq_ignore_ascii_case("aBc"), s[..2].eq_ignore_ascii_case(b"Gm"));
    let mut it = vec![String::from("a"), String::from("b"), String::from("c")].into_iter();
    it.next();
    let c = it.clone();
    println!("{:?} {:?}", c.collect::<Vec<_>>(), twice(it));
}
