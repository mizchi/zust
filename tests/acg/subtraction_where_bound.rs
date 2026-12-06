use std::ops::Sub;

struct Word<A, B>(A, B);
struct Zero;
struct One;
struct Output<T>(T);

impl<T, B> Sub<Zero> for Word<T, B> {
    type Output = Word<T, B>;
    fn sub(self, _: Zero) -> Self::Output { self }
}
impl<T> Sub<One> for Word<T, Zero> {
    type Output = Output<T>;
    fn sub(self, _: One) -> Self::Output { Output(self.0) }
}


trait Next { fn next(self) -> u8; }
impl Next for Output<u8> { fn next(self) -> u8 { self.0 } }
impl Next for Word<u8, Zero> { fn next(self) -> u8 { self.0 } }

fn apply<T, B>(word: Word<T, B>) -> u8
where Word<T, B>: Sub<One>, <Word<T, B> as Sub<One>>::Output: Next,
{
    (word - One).next()
}

fn main() {
    println!("{}", apply(Word(7u8, Zero)));
}
