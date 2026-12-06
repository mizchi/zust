fn id<T>(p: T) -> T { p }
fn main() {
    let p = id(({core::pin::pin!(42u32)},));
    println!("{}", *p.0);
}
