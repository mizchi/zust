#[repr(align(4096))]
#[derive(Clone, Default)]
struct Aligned(u8);
#[repr(align(4096))]
#[derive(Clone)]
struct Empty;
fn aligned<T>(value: &T) -> bool {
    value as *const T as usize % 4096 == 0
}
fn main() {
    let a = Box::new(Aligned(10));
    let b = a.clone();
    assert!(aligned(&*a) && aligned(&*b));
    assert_eq!(b.0, 10);
    let a: Box<[Aligned]> = Box::new([Aligned(1), Aligned(2)]);
    let b = a.clone();
    assert!(aligned(&a[0]) && aligned(&b[0]));
    assert_eq!(b[1].0, 2);
    let z = Box::new(Empty);
    let z2 = z.clone();
    assert!(aligned(&*z) && aligned(&*z2));
    let a: Box<Aligned> = Box::default();
    assert!(aligned(&*a));
    assert_eq!(a.0, 0);
}
