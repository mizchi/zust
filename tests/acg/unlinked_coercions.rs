// These bodies are legal even though they are never instantiated.
#![allow(dead_code)]
fn subtypes<'a, 'b, T>(xs: &'b [&'static T; 1], ys: &'b [&'a T]) {
    let _both = [xs, ys];
}

struct Holder<T>(T);
impl<T> Holder<T> {
    fn shadow(&self) {
        type T = i32;
        let _: T = 42;
    }
}

fn local<'a, T: 'static>(x: &'a T) -> impl Fn() -> &'a T {
    move || x
}

fn main() {}
