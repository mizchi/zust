struct Storage<A>(A);
struct Buffer<T, S>(T, S);

type Owned<T, const N: usize> = Buffer<T, Storage<[T; N]>>;

impl<T: Clone, const N: usize> Clone for Owned<T, N> {
    fn clone(&self) -> Self {
        Buffer(self.0.clone(), Storage(self.1.0.clone()))
    }
}

#[derive(Clone)]
struct Text<const N: usize> {
    bytes: Owned<u8, N>,
}

fn main() {
    let text = Text {
        bytes: Buffer(42, Storage([1, 2, 3])),
    };
    let cloned = text.clone();
    assert_eq!(cloned.bytes.0, 42);
    assert_eq!(cloned.bytes.1.0, [1, 2, 3]);
}
