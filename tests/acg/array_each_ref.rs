use std::cell::Cell;

fn names<const N: usize>(values: &[String; N]) -> [&String; N] {
    values.each_ref()
}

fn main() {
    let values = [String::from("alpha"), String::from("beta")];
    let refs = names(&values);
    assert_eq!(refs[0].as_str(), "alpha");
    assert!(core::ptr::eq(refs[1], &values[1]));

    let direct = values.each_ref().map(|value| value.len());
    assert_eq!(direct, [5, 4]);

    let empty: [String; 0] = [];
    let borrowed: [&String; 0] = empty.each_ref();
    assert!(borrowed.is_empty());

    struct CountDrop<'a>(&'a Cell<usize>);
    impl Drop for CountDrop<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    let drops = Cell::new(0);
    let _ = [CountDrop(&drops)].each_ref();
    assert_eq!(drops.get(), 1);
}
