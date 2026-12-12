use std::sync::Arc;

struct Store(u16);

fn accept(value: impl Into<Arc<Store>>) -> Arc<Store> {
    value.into()
}

fn map_text(value: Option<&str>) -> Option<Arc<str>> {
    value.map(Into::into)
}

fn main() {
    assert_eq!(accept(Store(42)).0, 42);
    let direct: Arc<Store> = Arc::from(Store(43));
    assert_eq!(direct.0, 43);
    assert_eq!(&*map_text(Some("mapped")).unwrap(), "mapped");
    let owned_reference: Arc<&str> = Arc::from("borrowed");
    assert_eq!(*owned_reference, "borrowed");
}
