use std::marker::PhantomData;
trait Config {
    const KIND: u8;
}
struct A;
struct B;
impl Config for A {
    const KIND: u8 = 17;
}
impl Config for B {
    const KIND: u8 = 19;
}
struct Lexer<'a, C> {
    value: &'a u8,
    _c: PhantomData<C>,
}
type Handler<C> = unsafe fn(&mut Lexer<'_, C>) -> u8;
fn plus<C: Config>(x: &mut Lexer<'_, C>) -> u8 {
    *x.value + C::KIND
}
unsafe fn identity<C: Config>(x: &mut Lexer<'_, C>) -> u8 {
    *x.value
}
static TABLE_A: [Handler<A>; 3] = [plus, identity::<A>, plus];
static TABLE_B: [Handler<B>; 2] = [plus, identity];
fn main() {
    let mut a = Lexer {
        value: &4,
        _c: PhantomData,
    };
    let mut b = Lexer {
        value: &9,
        _c: PhantomData,
    };
    unsafe {
        println!(
            "{} {} {} {}",
            TABLE_A[0](&mut a),
            TABLE_A[1](&mut a),
            TABLE_A[2](&mut a),
            TABLE_B[0](&mut b)
        );
    }
}
