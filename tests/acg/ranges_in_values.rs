use std::iter::empty;

fn shared<T: Sync + Send>(_: T) {}

fn main() {
    let n = 7;
    for i in { let end = 2; 0..end } { println!("block {}", i); }
    let starts = [0.., n ..];
    for r in starts {
        println!("{}", r.start);
    }
    for r in [..=2, ..=n] {
        println!("{}", r.end);
    }
    let f = 8;
    {
        println!("{}", f());
        fn f() -> i32 { 9 }
    }
    println!("{}", f);
    shared(empty::<*mut i32>());
}
