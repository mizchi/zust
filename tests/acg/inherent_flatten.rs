struct NestedError(u32);

impl NestedError {
    fn flatten(self) -> Self {
        Self(self.0 + 1)
    }
}

struct Errors(Option<NestedError>);

impl Iterator for Errors {
    type Item = NestedError;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.take()
    }
}

impl IntoIterator for NestedError {
    type Item = Self;
    type IntoIter = Errors;

    fn into_iter(self) -> Errors {
        Errors(Some(self))
    }
}

fn main() {
    let mut errors = NestedError(41).flatten().into_iter().map(|error| error.0);
    println!("{:?} {:?}", errors.next(), errors.next());
}
