// `use std::iter::from_fn;` and the fn by its bare name
use std::iter::from_fn;
use std::mem::swap;
use std::thread::spawn;
fn main() {
    let mut n = 0;
    let v: Vec<i32> = from_fn(|| { n += 1; if n < 4 { Some(n) } else { None } }).collect();
    let (mut a, mut b) = (1, 2);
    swap(&mut a, &mut b);
    println!("{v:?} {a} {b} {}", spawn(|| 5).join().unwrap());
}
