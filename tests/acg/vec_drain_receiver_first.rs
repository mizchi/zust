use std::cell::Cell;
fn next(i: &mut usize) -> usize { let v = *i; *i += 1; v }
struct S { bytes: Vec<u8> }
impl S {
    fn len(&self) -> usize { self.bytes.len() }
    fn cut(&mut self, n: usize) -> Vec<u8> { self.bytes.drain(..self.len() - n).collect() }
}
fn main() {
    let index = Cell::new(0);
    let mut data = vec![vec![1, 2, 3], vec![4, 5, 6]];
    let a: Vec<i32> = data[index.get()].drain(..{ index.set(1); 1 }).collect();
    println!("{:?} {:?}", a, data);
    let mut rows = vec![vec![1, 2, 3], vec![4, 5, 6]];
    let mut i = 0;
    let b: Vec<i32> = rows[next(&mut i)].drain(..next(&mut i)).collect();
    println!("{:?} {:?} {}", b, rows, i);
    let mut s = S { bytes: vec![1, 2, 3, 4] };
    println!("{:?} {:?}", s.cut(1), s.bytes);
}
