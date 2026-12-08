// `for d in a.data.iter_mut()` of a field whose type derefs to a slice (num-bigint's BigDigits): the loop's
// borrow is the deref_mut call's, no conflict with itself
enum Digits { Inline(Option<u64>), Heap(Vec<u64>) }
impl std::ops::Deref for Digits {
    type Target = [u64];
    fn deref(&self) -> &[u64] { match self { Digits::Inline(None) => &[], Digits::Inline(Some(x)) => std::slice::from_ref(x), Digits::Heap(xs) => xs } }
}
impl std::ops::DerefMut for Digits {
    fn deref_mut(&mut self) -> &mut [u64] { match self { Digits::Inline(None) => &mut [], Digits::Inline(Some(x)) => std::slice::from_mut(x), Digits::Heap(xs) => xs } }
}
struct Big { data: Digits }
fn div_rem_digit(mut a: Big, b: u64) -> (Big, u64) {
    let mut rem = 0;
    for d in a.data.iter_mut().rev() {
        let q = (*d + rem * 10) / b;
        rem = (*d + rem * 10) % b;
        *d = q;
    }
    (a, rem)
}
fn scale(a: &mut Big, b: u64) {
    let mut carry = 0;
    for a in a.data.iter_mut() {
        *a = *a * b + carry;
        carry = 0;
    }
    if carry != 0 { a.data = Digits::Inline(None); }
}
fn main() {
    let (x, r) = div_rem_digit(Big { data: Digits::Heap(vec![7, 9]) }, 2);
    let mut y = Big { data: Digits::Inline(Some(4)) };
    scale(&mut y, 3);
    println!("{:?} {r} {:?}", &x.data[..], &y.data[..]);
}
