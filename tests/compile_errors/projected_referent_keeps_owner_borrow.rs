use core::marker::PhantomData;

struct Mark<T, S>(T, PhantomData<S>);

trait Stream {
    type Checkpoint;
    fn checkpoint(&self) -> Self::Checkpoint;
    fn next(&mut self);
    fn reset(&mut self, checkpoint: &Self::Checkpoint);
}

impl<'s> Stream for &'s str {
    type Checkpoint = Mark<Self, Self>;

    fn checkpoint(&self) -> Self::Checkpoint {
        Mark(*self, PhantomData)
    }

    fn next(&mut self) {
        *self = &self[1..];
    }

    fn reset(&mut self, checkpoint: &Self::Checkpoint) {
        *self = checkpoint.0;
    }
}

fn main() {
    let mut source = String::from("ab");
    let mut input = source.as_str();
    let stream = &mut input;
    let checkpoint = stream.checkpoint();
    stream.next();
    source.push('!');
    assert_eq!(checkpoint.0, "ab");
}
