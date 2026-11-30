// `u8::checked_mul(x, o.try_into().ok()?)`: the try_into's integer from the inherent method's parameter, as in the method
// form (#306)
fn f(x: u8, o: u32) -> Option<u8> {
    u8::checked_mul(x, o.try_into().ok()?)
}
fn g(x: u8, o: u32) -> Option<u8> {
    x.checked_mul(o.try_into().ok()?)
}
fn main() {
    println!("{:?} {:?} {:?}", f(3, 4), f(3, 300), g(5, 2));
}
