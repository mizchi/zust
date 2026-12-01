fn take(a: u8, b: u8) -> u8 { a + b }
fn generic<T>(_: T, a: T, _: T) -> T { a }

struct Pair { left: u8, right: u8 }

fn main() {
    let a = 1;
    println!("{}", take(a, a.wrapping_add(1)));
    let b = 2;
    println!("{}", generic(9u8, b, b.wrapping_add(1)));
    let c = 3;
    let p = Pair { left: c, right: c.wrapping_add(1) };
    let d = 4;
    let tuple: (u8, u8) = (d, d.wrapping_add(1));
    println!("{} {} {} {}", p.left, p.right, tuple.0, tuple.1);
}
