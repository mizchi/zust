use std::borrow::Cow;

#[derive(Clone, Default)]
struct Callable(u32);

struct Field<'a> {
    callback: Cow<'a, Callable>,
}

fn parse<T: Default>() -> T {
    T::default()
}

fn prepare(preferred: &Option<Callable>) -> Field<'_> {
    Field {
        callback: preferred.as_ref().map_or_else(
            || Cow::Owned(parse()),
            Cow::Borrowed,
        ),
    }
}

fn main() {
    let preferred = Some(Callable(7));
    println!("{} {}", prepare(&preferred).callback.0, prepare(&None).callback.0);
}
