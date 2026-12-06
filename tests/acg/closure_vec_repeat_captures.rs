// A closure's `vec![x; n]` captures what `n` names: `self` through `self.n`, or a local.
extern crate alloc;

struct G {
    pool: Vec<Vec<u8>>,
    n: usize,
}

impl G {
    fn get(&mut self) -> Vec<u8> {
        self.pool.pop().unwrap_or_else(|| alloc::vec![7; self.n])
    }
    fn make(&self) -> Vec<u8> {
        (|| {
            let s: Vec<u8> = vec![1u8; self.n + 1];
            s
        })()
    }
}

fn main() {
    let mut g = G { pool: vec![], n: 3 };
    println!("{:?}", g.get());
    println!("{:?}", g.make());
    g.pool.push(vec![9]);
    println!("{:?}", g.get());
    let n = 2usize;
    let f = || {
        let s: Vec<u16> = vec![5; n];
        s
    };
    println!("{:?}", f());
}
