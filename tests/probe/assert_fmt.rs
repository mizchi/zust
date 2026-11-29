// assert! with a message to format: the formatted message, at the assert's place (checked against rustc; threads, so
// that each panic is seen)
use std::thread;

struct P {
    x: i32,
}

fn check(n: u32, max: u32) {
    assert!(n <= max, "{} is over {}", n, max);
}

fn main() {
    let _ = thread::spawn(|| check(7, 3)).join();
    let _ = thread::spawn(|| {
        let name = "abc";
        assert!(name.len() < 2, "{name} is too long ({} bytes)", name.len());
    })
    .join();
    let _ = thread::spawn(|| {
        let p = P { x: -1 };
        assert!(p.x >= 0, "x = {:?}, braces {{}}", p.x);
    })
    .join();
    let _ = thread::spawn(|| {
        assert!(1 + 1 == 3, "literal {{only}}");
    })
    .join();
    let _ = thread::spawn(|| {
        let v = vec![1, 2, 3];
        assert!(v.iter().all(|&x| x < 3), "v = {v:?}",);
    })
    .join();
    assert!(true, "never {}", 1);
    check(1, 3);
    println!("ok");
    assert!(false, "plain message");
}
