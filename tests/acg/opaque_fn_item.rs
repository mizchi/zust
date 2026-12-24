fn provide() -> impl Copy {
    provide
}
fn other() -> impl Copy {
    other
}
fn duplicate<T: Copy>(x: T) -> (T, T) {
    (x, x)
}
fn empty<'a: 'b, 'b: 'a>() -> impl IntoIterator<Item = (&'a u8, impl Into<(&'b u8, &'a u8)>)> {
    None::<(_, (_, _))>
}
fn main() {
    assert_eq!(empty().into_iter().count(), 0);
    let x = provide();
    let pair = duplicate(x);
    assert_eq!(std::mem::size_of_val(&pair), 0);
    assert_eq!(std::mem::size_of_val(&other()), 0);
    println!("{}", std::mem::size_of_val(&x));
}
