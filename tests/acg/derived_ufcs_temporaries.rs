// A derive's comparison by its qualified path keeps its operands' temporaries to the end of the statement, as the
// operator does: `D1` after `A`, not before it (the argument `&&s` reaches `&S` by a deref)
#[derive(PartialEq, PartialOrd)]
struct S(u8);
impl Drop for S {
    fn drop(&mut self) {
        print!("D{}", self.0);
    }
}
fn make() -> S {
    S(1)
}
fn use_two(b: bool, _u: ()) {
    println!(" {}", b);
}
fn main() {
    let s = S(2);
    use_two(<S as PartialEq>::eq(&make(), &&s), { print!("A"); });
    use_two(make() == s, { print!("B"); });
    use_two(<S as PartialOrd>::lt(&&make(), &s), { print!("C"); });
    use_two(<S as PartialEq>::ne(&make(), &&&s), { print!("E"); });
    println!();
}
