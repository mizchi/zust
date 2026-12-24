fn save<'a>(input: &'a ()) -> impl Fn() + 'a {
    || {
        consume::<&'a ()>(input);
    }
}

fn consume<T>(_: T) {}
fn main() {}
