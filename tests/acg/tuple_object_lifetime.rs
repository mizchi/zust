trait ReadPair<'a> {
    fn value(&self) -> isize;
}

impl<'a> ReadPair<'a> for (isize, isize) {
    fn value(&self) -> isize {
        self.0 + self.1
    }
}

struct View<'a> {
    data: &'a dyn ReadPair<'a>,
}

trait Factory {
    fn make() -> Self;
}

impl<'a> Factory for Box<dyn ReadPair<'a> + 'static> {
    fn make() -> Self {
        Box::new((3isize, 4isize)) as Box<dyn ReadPair>
    }
}

fn make<T: Factory>() -> T {
    Factory::make()
}

fn value_of<'a, T: ReadPair<'a>>(x: &'a T) -> isize {
    x.value()
}

fn main() {
    let pair = (8, 10);
    let data = &pair as &dyn ReadPair;
    let view = View { data };
    assert_eq!(value_of(&pair), 18);
    let owned: Box<dyn ReadPair> = make();
    println!("{} {}", view.data.value(), owned.value());
}
