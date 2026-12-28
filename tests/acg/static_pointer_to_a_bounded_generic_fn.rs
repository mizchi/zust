// A static that holds a pointer to a generic fn with bounds and a const parameter, which the type of the static or
// the fn's written arguments decide: a lazily made table (primeorder's basepoint tables).
use std::ops::Deref;
use std::sync::LazyLock;
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct P(u32);
struct Table<T, const W: usize> {
    tables: LazyLock<[T; W]>,
}
impl<T: Copy + Default, const W: usize> Table<T, W> {
    const fn new() -> Self {
        fn init<T: Copy + Default, const N: usize>() -> [T; N] {
            [T::default(); N]
        }
        Self {
            tables: LazyLock::new(init),
        }
    }
}
impl<T, const W: usize> Deref for Table<T, W> {
    type Target = [T; W];
    fn deref(&self) -> &[T; W] {
        LazyLock::force(&self.tables)
    }
}
impl Table<P, 4> {
    fn at(&self, i: usize) -> P {
        self[i]
    }
}
struct Filler<P: 'static, const W: usize> {
    f: fn() -> [P; W],
}
fn fill<Q: Copy + Default, const N: usize>() -> [Q; N] {
    [Q::default(); N]
}
impl<P: Copy + Default, const W: usize> Filler<P, W> {
    const fn new() -> Self {
        Self { f: fill }
    }
}
static TABLE: Table<P, 4> = Table::new();
static A: Filler<u8, 4> = Filler::new();
static B: Filler<u8, 3> = Filler { f: fill };
static C: Filler<u8, 2> = Filler { f: fill::<u8, 2> };
static D: LazyLock<[u8; 3]> = LazyLock::new(fill);
static E: LazyLock<[P; 1]> = LazyLock::new(fill::<P, 1>);
fn main() {
    println!("{:?} {} {:?}", TABLE[1], TABLE.len(), TABLE.at(2));
    println!("{:?} {:?} {:?} {:?} {:?}", (A.f)(), (B.f)(), (C.f)(), *D, *E);
}
