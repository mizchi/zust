use core::convert::Infallible;

#[derive(Clone, Copy)]
struct Number(u32);

trait Inhabited {}
impl Inhabited for Number {}

trait With<T> {
    fn with<O, F: FnOnce(T) -> O>(self, f: F) -> O;
}

impl<T: Inhabited> With<T> for T {
    fn with<O, F: FnOnce(T) -> O>(self, f: F) -> O { f(self) }
}

impl<T> With<T> for Infallible {
    fn with<O, F: FnOnce(T) -> O>(self, _f: F) -> O { match self {} }
}

enum Container<P> {
    Value(P),
    Empty,
}

struct Spanned<V> { value: V, span: u32 }

impl<V> Spanned<V> {
    fn new(value: V, span: u32) -> Self { Self { value, span } }
}

trait Render {
    fn render(&self, out: &mut u32);
}

impl<P: With<Number> + Copy> Render for Spanned<Container<P>> {
    fn render(&self, out: &mut u32) {
        use Container::*;
        match &self.value {
            Value(prim) => prim.with(|value| Spanned::new(value, self.span).render(out)),
            Empty => *out = 0,
        }
    }
}

impl Render for Spanned<Number> {
    fn render(&self, out: &mut u32) { *out = self.value.0 + self.span; }
}

fn main() {
    let mut out = 0;
    Spanned::new(Container::Value(Number(40)), 2).render(&mut out);
    assert_eq!(out, 42);
    Spanned::new(Container::<Infallible>::Empty, 2).render(&mut out);
    assert_eq!(out, 0);
}
