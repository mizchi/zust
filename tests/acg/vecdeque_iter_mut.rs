// VecDeque::iter_mut (and `for x in &mut d`), and IntoIterator::into_iter(&mut v) / (&v): the reference is Self
use std::collections::VecDeque;
fn bump(d: &mut VecDeque<i32>) { for x in d.iter_mut() { *x *= 10; } }
fn main() {
    let mut d: VecDeque<i32> = VecDeque::new();
    d.push_back(1); d.push_back(2); d.push_front(0); d.push_back(3);
    for x in d.iter_mut() { *x += 1; }
    println!("{:?}", d);
    for x in &mut d { *x *= 2; }
    println!("{:?}", d);
    bump(&mut d);
    println!("{:?}", d);
    let mut it = d.iter_mut();
    if let Some(b) = it.next_back() { *b = -1; }
    if let Some(f) = it.next() { *f = -2; }
    let n = d.iter_mut().count();
    println!("{:?} {}", d, n);
    let s: i32 = d.iter_mut().map(|x| *x).sum();
    println!("{}", s);
    let mut e: VecDeque<String> = VecDeque::new();
    e.push_back("a".to_string()); e.push_front("b".to_string());
    for s in e.iter_mut() { s.push('!'); }
    println!("{:?}", e);
    let mut v = vec![1, 2, 3];
    for x in IntoIterator::into_iter(&mut v) { *x += 1; }
    let t: Vec<&i32> = IntoIterator::into_iter(&v).collect();
    println!("{:?} {:?}", v, t);
}
