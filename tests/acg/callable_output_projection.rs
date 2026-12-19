trait Apply<Input> {
    type Output;
    fn apply(self, input: Input) -> Self::Output;
}

impl<F, Input, Output> Apply<Input> for F
where
    F: FnOnce(Input) -> Output,
{
    type Output = Output;

    fn apply(self, input: Input) -> Output {
        self(input)
    }
}

struct MapOk<F>(F);

impl<F, T, E> Apply<Result<T, E>> for MapOk<F>
where
    F: Apply<T>,
{
    type Output = Result<F::Output, E>;

    fn apply(self, input: Result<T, E>) -> Self::Output {
        match input {
            Ok(value) => Ok(self.0.apply(value)),
            Err(error) => Err(error),
        }
    }
}

struct Compute<F>(F);

impl<F: Apply<Result<u8, ()>>> Compute<F> {
    fn run(self) -> F::Output {
        self.0.apply(Ok(2))
    }
}

fn main() {
    let result = Compute(MapOk(|value: u8| value + 1)).run();
    println!("{:?}", result.map(|value| value * 10));
    let result = Compute(MapOk(|value| value + 1)).run();
    println!("{:?}", result.map(|value| value * 10));
}
