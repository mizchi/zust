trait Source {
    type View<'a: 'b, 'b: 'c, 'c>: 'c;
}

fn inspect<'a, T: Source>(_: &'a str) -> fn(T::View<'a, '_, 'static>) {
    loop {}
}

fn unused<T: Source>() {
    let f = inspect::<T>(&String::new());
    drop(f);
}

fn main() {}
