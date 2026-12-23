struct Pair(u8, u16);

enum Value {
    Num(u32),
}

const NEW: fn(u8, u16) -> Pair = Pair;
fn factory() -> fn(u32) -> Value {
    Value::Num
}

fn main() {
    assert_eq!(NEW as *const (), Pair as *const ());
    assert_eq!(factory() as *const (), Value::Num as *const ());
    let Pair(a, b) = NEW(3, 5);
    let Value::Num(c) = factory()(7);
    println!("{a} {b} {c}");
}
