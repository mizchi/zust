// A method that several traits of a type parameter's bounds declare is the one rustc's probe takes: for a value,
// `self` before `&self` before `&mut self`; for a `&T`, `&self` first; for a `&mut T`, `&mut self` first. Whatever
// the order of the bounds, and a supertrait's before its subtrait's.
trait BorrowRun { fn run(&self) -> u8; }
trait EatRun { fn run(self) -> u8; }
trait MutRun { fn run(&mut self) -> u8; }
trait Base { fn go(self) -> u8; }
trait Child: Base { fn go(&self) -> u8; }

#[derive(Clone, Copy)]
struct S;
impl BorrowRun for S { fn run(&self) -> u8 { 1 } }
impl MutRun for S { fn run(&mut self) -> u8 { 2 } }
impl EatRun for S { fn run(self) -> u8 { 3 } }
impl Base for S { fn go(self) -> u8 { 4 } }
impl Child for S { fn go(&self) -> u8 { 5 } }

fn borrow_eat<T: BorrowRun + EatRun>(t: T) -> u8 { t.run() }
fn eat_borrow<T: EatRun + BorrowRun>(t: T) -> u8 { t.run() }
fn split<T>(t: T) -> u8 where T: BorrowRun, T: EatRun { t.run() }
fn mut_borrow<T: MutRun + BorrowRun>(mut t: T) -> u8 { t.run() }
fn borrow_mut<T: BorrowRun + MutRun>(mut t: T) -> u8 { t.run() }
fn mut_eat<T: MutRun + EatRun>(mut t: T) -> u8 { t.run() }
fn by_mut_ref<T: BorrowRun + MutRun>(t: &mut T) -> u8 { t.run() }
fn by_ref<T: MutRun + BorrowRun>(t: &T) -> u8 { t.run() }
fn by_ref_eat<T: BorrowRun + EatRun>(t: &T) -> u8 { t.run() }
fn child<T: Child>(t: T) -> u8 { t.go() }
fn child_ref<T: Child>(t: &T) -> u8 { t.go() }

fn main() {
    let mut s = S;
    println!("{} {} {}", borrow_eat(S), eat_borrow(S), split(S));
    println!("{} {} {}", mut_borrow(S), borrow_mut(S), mut_eat(S));
    println!("{} {} {}", by_mut_ref(&mut s), by_ref(&s), by_ref_eat(&s));
    println!("{} {}", child(S), child_ref(&s));
}
