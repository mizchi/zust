fn take(a: u8, b: u8) -> u8 { a + b }
fn generic<T>(_: T, a: T, _: T) -> T { a }

struct Pair { left: u8, right: u8 }

struct S<T> { value: T }
impl<T> S<T> { fn take(&self, _: T, last: T) -> T { last } }
fn by_ref(pair: &(u8, u8)) -> u8 { pair.1 }

fn main() {
    let s = S { value: 0u8 };
    let n = 1;
    let m = 2;
    println!("{} {}", s.take(n, n.wrapping_add(1)), by_ref(&(m, m.wrapping_add(1))));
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
