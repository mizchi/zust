// `VecDeque::drain` by every kind of range (bytes' `impl Buf for VecDeque<u8>` advances with `self.drain(..cnt)`):
// the drained items come out in order, the rest keeps its order, and dropping the iterator still removes the range
use std::collections::VecDeque;
fn main() {
    let mut d: VecDeque<u8> = VecDeque::new();
    for i in 0..10u8 {
        d.push_back(i);
    }
    d.drain(..3);
    println!("{:?}", d);
    let v: Vec<u8> = d.drain(2..4).collect();
    println!("{:?} {:?}", v, d);
    let w: Vec<u8> = d.drain(..).collect();
    println!("{:?} {}", w, d.len());
    // (wrapped around: the front was pushed after the back)
    let mut q: VecDeque<String> = VecDeque::with_capacity(4);
    for i in 0..3 {
        q.push_back(format!("b{i}"));
    }
    q.pop_front();
    q.push_front("f0".to_string());
    q.push_front("f1".to_string());
    let mid: Vec<String> = q.drain(1..=2).collect();
    println!("{:?} {:?}", mid, q);
    let tail: Vec<String> = q.drain(1..).collect();
    println!("{:?} {:?}", tail, q);
    q.push_back("z".to_string());
    let mut it = q.drain(..1);
    println!("{:?} {:?}", it.next(), it.next());
    drop(it);
    println!("{:?}", q);
    let none: Vec<String> = q.drain(1..1).collect();
    println!("{:?} {:?}", none, q);
}
