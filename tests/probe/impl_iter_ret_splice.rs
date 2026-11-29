// `-> impl Iterator` of `Vec::splice` (matchit's `UnescapedRoute::splice`, with `Range::len` and
// `usize::checked_add_signed`), and splice itself (#262)
use std::ops::Range;
struct UnescapedRoute { inner: Vec<u8>, escaped: Vec<usize> }
impl UnescapedRoute {
    fn splice(&mut self, range: Range<usize>, replace: Vec<u8>) -> impl Iterator<Item = u8> + '_ {
        self.escaped.retain(|x| !range.contains(x));
        let offset = (replace.len() as isize) - (range.len() as isize);
        for i in &mut self.escaped {
            if *i > range.end {
                *i = i.checked_add_signed(offset).unwrap();
            }
        }
        self.inner.splice(range, replace)
    }
}
fn main() {
    let mut r = UnescapedRoute { inner: b"/users/{id}/posts".to_vec(), escaped: vec![2, 8, 13] };
    let old: Vec<u8> = r.splice(7..11, b"{user_id}".to_vec()).collect();
    println!("{} {} {:?}", String::from_utf8(old).unwrap(), String::from_utf8(r.inner.clone()).unwrap(), r.escaped);
    let old: Vec<u8> = r.splice(0..6, Vec::new()).collect();
    println!("{:?} {} {:?}", old, String::from_utf8(r.inner.clone()).unwrap(), r.escaped);
    let mut v = vec![1u32, 2, 3, 4, 5];
    let out: Vec<u32> = v.splice(1..3, vec![7u32, 8, 9]).collect();
    println!("{:?} {:?}", out, v);
    let out: Vec<u32> = v.splice(2..2, std::iter::repeat(0u32).take(2)).collect();
    println!("{:?} {:?}", out, v);
    let (n, none): (usize, Vec<u32>) = (v.len(), Vec::new());
    let out: Vec<u32> = v.splice(5..n, none).collect();
    println!("{:?} {:?} {}", out, v, (3..10usize).len());
}
