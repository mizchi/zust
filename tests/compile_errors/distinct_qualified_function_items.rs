trait DefaultCallback {
    fn callback() {}
}

impl<T> DefaultCallback for T {}

fn same<T>(_: T, _: T) {}

fn main() {
    same(<u8 as DefaultCallback>::callback, <u16 as DefaultCallback>::callback);
}
