struct Iter<'a, T> {
    slice: &'a [T],
}
impl<'a, T> Iter<'a, T> {
    const N: u8 = 4;
    fn of(slice: &'a [T]) -> Self {
        Self { slice }
    }
}
type Type<T> = T;
fn main() {
    let xs = [1u8, 2, 3];
    let a = Type::<Iter<'_, u8>> { slice: &xs };
    let Type::<Iter<'_, u8>> { slice } = a;
    println!("{}", slice.len());
    let b = <Type<Iter<'_, u8>>>::of(&xs);
    println!("{} {}", b.slice.len(), <Type<Iter<'_, u8>>>::N);
    type Local<A> = A;
    let c = Local::<Iter<'_, u8>> { slice: &xs };
    println!("{}", c.slice.len());
}
