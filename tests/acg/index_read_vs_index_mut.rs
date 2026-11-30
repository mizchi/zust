// (#464 review) a read through a program's Index / IndexMut calls index, a write or a `&mut` index_mut: the two impls
// may give different elements (here index_mut gives the slot after)
use std::ops::{Index, IndexMut};
#[derive(Clone, Copy)]
struct Id(usize);
impl<T> Index<Id> for Vec<T> {
    type Output = T;
    fn index(&self, i: Id) -> &T { &self.as_slice()[i.0] }
}
impl<T> IndexMut<Id> for Vec<T> {
    fn index_mut(&mut self, i: Id) -> &mut T { &mut self.as_mut_slice()[i.0 + 1] }
}
struct Grid { cells: Vec<Vec<i32>> }
impl Index<usize> for Grid {
    type Output = Vec<i32>;
    fn index(&self, i: usize) -> &Vec<i32> { &self.cells[i] }
}
impl IndexMut<usize> for Grid {
    fn index_mut(&mut self, i: usize) -> &mut Vec<i32> { &mut self.cells[i + 1] }
}
fn main() {
    let mut v = vec![10, 20, 30];
    let r = v[Id(0)];
    v[Id(0)] = 99;
    let m = &mut v[Id(1)];
    *m += 1;
    println!("{} {:?}", r, v);
    let mut g = Grid { cells: vec![vec![1], vec![2], vec![3]] };
    let first = g[0].len();
    g[0].push(7);
    g[1][0] = 5;
    let f0 = &g[0];
    println!("{} {:?}", first, f0);
    println!("{:?}", g.cells);
}
