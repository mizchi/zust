// A closure's parameter without a type that is given to a method several impls have (`c.eat(x)`): the type is that of the
// closure's call after it, or of the bound, not the first impl's.
trait Src {
    type Item;
}
trait Cons<A> {
    fn eat(self, a: A) -> String;
}
trait Feed: Src + Cons<<Self as Src>::Item> {}

#[derive(Clone, Copy)]
struct K;
impl Src for K {
    type Item = u32;
}
impl Cons<bool> for K {
    fn eat(self, a: bool) -> String {
        format!("bool {a}")
    }
}
impl Cons<u32> for K {
    fn eat(self, a: u32) -> String {
        format!("u32 {a}")
    }
}
impl Cons<i64> for K {
    fn eat(self, a: i64) -> String {
        format!("i64 {a}")
    }
}
impl Feed for K {}

fn by_argument(c: K, a: u32) -> String {
    let f = move |x| c.eat(x);
    f(a)
}
fn by_bound<C: Cons<u32>>(c: C, a: u32) -> String {
    let f = move |x| c.eat(x);
    f(a)
}
fn by_parameter<C: Cons<A>, A>(c: C, a: A) -> String {
    let f = move |x| c.eat(x);
    f(a)
}
fn by_supertrait<C: Feed>(c: C, a: C::Item) -> String {
    let f = move |x| c.eat(x);
    f(a)
}

fn main() {
    println!("{} {}", by_argument(K, 7), by_bound(K, 8));
    println!("{} {} {}", by_parameter(K, 9i64), by_parameter(K, true), by_supertrait(K, 10));
    println!("{} {}", const { K }.eat(1i64), const { "abc" }.len());
}
