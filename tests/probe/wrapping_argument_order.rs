fn take(a: u8, b: u8) -> u8 { a + b }
fn generic<T>(_: T, a: T, _: T) -> T { a }

struct Pair { left: u8, right: u8 }

struct S<T> { value: T }
impl<T> S<T> { fn take(&self, _: T, last: T) -> T { last } }
fn by_ref(pair: &(u8, u8)) -> u8 { pair.1 }

struct TuplePair<T>(T, T);
enum E<T> { Pair(T, T) }

struct Callback { f: fn(u8, u8) -> u8 }
fn sum(a: u8, b: u8) -> u8 { a + b }
trait Take { fn wrapping_add(self, a: u8, b: u8) -> u8; }
impl Take for bool { fn wrapping_add(self, a: u8, b: u8) -> u8 { a + b } }

fn first<T>(p: (u8, T)) -> u8 { p.0 }
fn from_slice(p: &[(u8, u8)]) -> u8 { p[0].1 }
fn from_array(p: &[(u8, u8); 2]) -> u8 { p[0].1 }
struct Fields<A, B> { a: A, b: B }
fn field_arg<T>(p: Fields<u8, T>) -> u8 { p.a }
fn main() {
    let n = 6;
    println!("{}", field_arg(Fields { a: n, b: n.wrapping_add(1) }));
    let n = 1;
    let m = 2;
    let l = 3;
    println!("{} {} {}", first(match true { true => (n, n.wrapping_add(1)), false => (0, 0) }),
        first(if false { (0, 0) } else { (m, m.wrapping_add(1)) }), first(loop { break (l, l.wrapping_add(1)); }));
    let a = 3;
    let b = 7;
    let c = 9;
    println!("{} {} {}", first((a, a.wrapping_add(1))), from_slice(&[(b, b.wrapping_add(1))]), from_array(&[(c, c.wrapping_add(1)); 2]));
    let callbacks = Callback { f: sum };
    let n = 2;
    let first = (callbacks.f)(n, n.wrapping_add(1));
    let m = 3;
    let second = true.wrapping_add(m, m.wrapping_add(1));
    println!("{} {}", first, second);
    let from_closure: fn() -> (u8, u8) = || { let n = 6; (n, n.wrapping_add(1)) };
    let n = 7;
    let from_break: (u8, u8) = loop { break (n, n.wrapping_add(1)); };
    println!("{} {}", from_closure().1, from_break.1);
    let mut p = (0u8, 0u8);
    let input = 4;
    p = (input, input.wrapping_add(1));
    println!("{} {}", p.0, p.1);
    let x = 1;
    let from_result: u8 = generic(x, x.wrapping_add(1), x);
    let y = 2;
    let rows = [(0u8, 0u8), (y, y.wrapping_add(1))];
    println!("{} {}", from_result, rows[1].1);
    let one = 1;
    let pair = TuplePair::<u8>(one, one.wrapping_add(1));
    let two = 2;
    let E::Pair(a, b): E<u8> = E::Pair(two, two.wrapping_add(1));
    let three = 3;
    let matched: (u8, u8) = match true { true => (three, three.wrapping_add(1)), false => (0, 0) };
    println!("{} {} {} {} {} {}", pair.0, pair.1, a, b, matched.0, matched.1);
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
