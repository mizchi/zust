#[derive(Default)]
struct Predicate(u32);

fn parse<T: Default>(_: u32) -> T {
    T::default()
}

fn bounds(padding: Option<u32>) -> Vec<Predicate> {
    let field_bounds = vec![Predicate(42)];
    let padding_bound = padding.map(|case| {
        parse(case)
    });
    field_bounds.into_iter().chain(padding_bound).collect()
}

fn main() {
    assert_eq!(bounds(Some(3)).len(), 2);
    assert_eq!(bounds(None)[0].0, 42);
}
