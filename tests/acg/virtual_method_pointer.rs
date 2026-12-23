trait Value {
    fn value(&self, add: u32) -> u32;
}

struct A(u32);
struct B(u32);

impl Value for A {
    fn value(&self, add: u32) -> u32 { self.0 + add }
}

impl Value for B {
    fn value(&self, add: u32) -> u32 { self.0 * add }
}

const fn method<T: Value + ?Sized>() -> fn(&T, u32) -> u32 { Value::value }

trait Join<Rhs> {
    fn join(self, rhs: Rhs) -> u64;
}

impl Join<u32> for u32 {
    fn join(self, rhs: u32) -> u64 { (self + rhs) as u64 }
}

impl Join<u64> for u32 {
    fn join(self, rhs: u64) -> u64 { self as u64 * rhs }
}

trait Record {
    type Output;
}

struct Pair<T, U = u16> { a: T, b: U }

impl Record for u8 {
    type Output = Pair<u8>;
}

fn projected<T: Record<Output = Pair<u8>>>() -> u16 {
    let pair = T::Output { a: 1, b: 2 };
    let T::Output { a, b } = pair;
    a as u16 + b
}

trait Width: Sized {
    fn width() -> usize { std::mem::size_of::<Self>() }
}
impl<T> Width for T {}

fn main() {
    static WIDTH: fn() -> usize = bool::width;
    static DEFAULT: fn() -> i32 = <i32 as Default>::default;
    let width: fn() -> usize = bool::width;
    assert_eq!(WIDTH(), width());
    assert_eq!(DEFAULT(), 0);
    let add: fn(i32, i32) -> i32 = <i32 as std::ops::Add>::add;
    let zero: fn() -> i32 = <i32>::default;
    let clone: fn(&i32) -> i32 = i32::clone;
    println!("{} {} {}", projected::<u8>(), width(), add(clone(&4), zero()));
    let call = method::<dyn Value>();
    let join: fn(u32, u64) -> u64 = Join::join;
    println!("{} {} {}", call(&A(5), 3), call(&B(5), 3), join(4, 7));
}
