// An empty `alloc::vec![]` / `std::vec![]` (a path to std's macro) takes its element type from later pushes, as
// `vec![]` does (regex-automata's `let mut nfa_ids = alloc::vec![];` filled in a closure)
extern crate alloc;
#[derive(Debug, Clone, Copy)]
struct Sid(u32);
struct R(Vec<u32>);
impl R {
    fn each<F: FnMut(Sid)>(&self, mut f: F) {
        for &x in self.0.iter() {
            f(Sid(x));
        }
    }
}
fn main() {
    let r = R(vec![1, 2]);
    let mut ids = alloc::vec![];
    r.each(|sid| ids.push(sid));
    let mut more = std::vec![];
    more.push(ids.len() as u8);
    println!("{:?} {:?}", ids, more);
}
