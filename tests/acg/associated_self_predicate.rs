trait Convert<Input> {
    type Output;
    fn convert(self, input: Input) -> Self::Output;
}

trait ConvertAgain<Input>: Convert<Input> {
    fn convert_again(&mut self, input: Input) -> Self::Output;
}

#[derive(Copy, Clone)]
struct Same;

impl<T> Convert<(T, T)> for Same {
    type Output = T;
    fn convert(self, input: (T, T)) -> T {
        input.0
    }
}

impl<T> ConvertAgain<T> for Same
where
    Self: Convert<T>,
{
    fn convert_again(&mut self, input: T) -> Self::Output {
        self.convert(input)
    }
}

fn main() {
    let mut same = Same;
    println!("{} {}", same.convert_again((7u16, 9u16)), same.convert_again(("a", "b")));
}
