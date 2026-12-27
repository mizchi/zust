trait Render<P, M = ()> {
    fn call(&self, p: P) -> u8;
}
impl<F: Fn(P) -> u8, P> Render<P> for F {
    fn call(&self, p: P) -> u8 {
        self(p)
    }
}
struct NoProps;
impl<F: Fn() -> u8> Render<(), NoProps> for F {
    fn call(&self, _: ()) -> u8 {
        self()
    }
}
fn install<P, M, F: Render<P, M>>(_: F) {}
fn zero() -> u8 {
    7
}
fn main() {
    install::<(), (), _>(zero);
}
