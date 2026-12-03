struct W<T>(Vec<T>);
impl<T: Clone> W<T> {
    fn ext(&mut self, o: &[T]) { Vec::extend_from_slice(&mut self.0, o) }
    fn ext2(&mut self, o: &[T]) { self.0.extend_from_slice(o) }
}
#[derive(Debug)]
struct C(u8);
impl Clone for C {
    fn clone(&self) -> C { println!("clone {}", self.0); C(self.0 + 10) }
}
impl Drop for C {
    fn drop(&mut self) { println!("drop {}", self.0); }
}
#[derive(Debug)]
struct N(u8);
impl Clone for N {
    fn clone(&self) -> N { println!("clone n{}", self.0); N(self.0 + 100) }
}
fn main() {
    let mut w = W(vec![String::from("a")]);
    w.ext(&[String::from("b")]);
    w.ext2(&[String::from("c")]);
    println!("{:?}", w.0);
    let mut n = W(vec![1u8]);
    n.ext(&[2, 3]);
    n.ext2(&[]);
    println!("{:?}", n.0);
    let mut v = vec![C(1)];
    {
        let src = [C(2), C(3)];
        v.extend_from_slice(&src);
        println!("{:?}", v);
    }
    let mut m = vec![N(1)];
    m.extend_from_slice(&[N(2)]);
    println!("{:?}", m);
    let mut t: Vec<(u8, &str)> = vec![];
    t.extend_from_slice(&[(1, "x"), (2, "y")]);
    println!("{:?}", t);
    let mut vv: Vec<Vec<u8>> = Vec::new();
    vv.extend_from_slice(&[vec![1], vec![2, 3]]);
    println!("{:?}", vv);
}
