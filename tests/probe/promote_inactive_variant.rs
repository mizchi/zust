// Promotion is decided by the value a `&` builds, not by its type (#433): `&None` of an `Option<&D>` (D has a Drop
// impl) or of an `Option<&Cell<u64>>` holds neither, so it is promoted and outlives the fn, as are a fieldless variant
// of an enum with a Cell in another variant, `[None, None]`, `[C; 3]` of a named constant of a type that is not Copy,
// and `[D(4); 1]` / `[D(5); 0]` (no copies). clobber overwrites the stack before the references are read
use std::cell::Cell;

struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
#[derive(Debug)]
struct N(u64);
#[derive(Debug)]
#[allow(dead_code)]
enum E {
    A,
    B(Cell<u8>),
    S(String),
}
const C: N = N(3);

fn empty() -> &'static Option<&'static D> {
    &None
}
fn empty_cell() -> &'static Option<&'static Cell<u64>> {
    &None
}
fn unit() -> &'static E {
    &E::A
}
fn nones() -> &'static [Option<&'static String>; 2] {
    &[None, None]
}
fn named() -> &'static [N; 3] {
    &[C; 3]
}
fn one() -> &'static [N; 1] {
    &[N(4); 1]
}
fn zero() -> &'static [N; 0] {
    &[N(5); 0]
}
fn clobber(n: u64) -> u64 {
    let x = [n; 64];
    x.iter().sum()
}

fn main() {
    let (r, c, u, ns) = (empty(), empty_cell(), unit(), nones());
    let (n, o, z) = (named(), one(), zero());
    println!("{}", clobber(1));
    println!("{} {}", r.is_none(), c.is_none());
    println!("{:?} {:?} {:?} {:?} {:?}", u, ns, n, o, z);
}
