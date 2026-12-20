fn mapped<T, U>(x: T, f: fn(T) -> U) -> U {
    f(x)
}
fn main() {
    let y: Result<u8, ()> = mapped(1u8, Ok as _);
    println!("{:?}", y);
}
