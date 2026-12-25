#[derive(Clone, Copy)]
struct Size<T>(T);

impl<T: Copy> Size<T> {
    fn copy_other<B: core::borrow::Borrow<Self>>(&self, other: B) -> Self {
        let other = other.borrow();
        Size(other.0)
    }
}

fn main() {
    let a = Size(3);
    let b = Size(4);
    println!("{} {}", a.copy_other(b).0, b.copy_other(&a).0);
}
