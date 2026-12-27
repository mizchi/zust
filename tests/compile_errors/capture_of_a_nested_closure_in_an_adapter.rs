// The adapter that `map` gives still calls the closure, whose nested closure borrows `dwp`.
struct Object<'a> {
    d: &'a [u8],
}
impl<'a> Object<'a> {
    fn section(&self, n: usize) -> Option<&'a [u8]> {
        self.d.get(n..)
    }
}
fn new<'d>(dwp: Object<'d>) -> Vec<Option<&'d [u8]>> {
    let v: Vec<_> = [1usize, 2]
        .iter()
        .map(|&k| Some(k).and_then(|k| dwp.section(k)))
        .collect();
    drop(dwp);
    v
}
fn bad<'d>(dwp: Object<'d>) -> usize {
    let it = [1usize, 2].iter().map(|&k| Some(k).and_then(|k| dwp.section(k)));
    drop(dwp);
    it.count()
}
fn main() {
    println!("{:?} {}", new(Object { d: &[1, 2] }), bad(Object { d: &[1, 2] }));
}
