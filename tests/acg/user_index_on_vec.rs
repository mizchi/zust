// a Vec / slice indexed by a type of the program's through its own `impl<T> Index<Sid> for Vec<T>` / `for [T]` (#259,
// aho-corasick's StateID): the impl's index / index_mut, reads and writes, not the builtin indexing by usize
#[derive(Clone, Copy, Debug)]
struct Sid(u32);
impl<T> core::ops::Index<Sid> for [T] {
    type Output = T;
    fn index(&self, i: Sid) -> &T { &self[i.0 as usize] }
}
impl<T> core::ops::IndexMut<Sid> for [T] {
    fn index_mut(&mut self, i: Sid) -> &mut T { &mut self[i.0 as usize] }
}
impl<T> core::ops::Index<Sid> for Vec<T> {
    type Output = T;
    fn index(&self, i: Sid) -> &T { &self.as_slice()[i] }
}
impl<T> core::ops::IndexMut<Sid> for Vec<T> {
    fn index_mut(&mut self, i: Sid) -> &mut T { &mut self.as_mut_slice()[i] }
}
// (a key with only Index: a read of an owned Vec takes index, not an index_mut that does not exist)
#[derive(Clone, Copy)]
struct Rd(usize);
impl<T> core::ops::Index<Rd> for Vec<T> {
    type Output = T;
    fn index(&self, i: Rd) -> &T { &self.as_slice()[i.0] }
}
fn main() {
    let w = vec![7, 8, 9];
    let mut m = vec![1, 2];
    m.push(3);
    println!("{} {}", w[Rd(2)], m[Rd(0)]);
    let mut v = vec![10, 20, 30];
    v[Sid(1)] = 21;
    let s: &[i32] = &v;
    println!("{} {} {}", v[Sid(1)], s[Sid(2)], v[0]);
}
