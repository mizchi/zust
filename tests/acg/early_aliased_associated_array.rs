use std::cell::UnsafeCell;

trait Generator {
    type Output;
    fn generate(&self, out: &mut Self::Output);
}

struct Core<R>(R);
type Inner = Core<u8>;
type Results = <Inner as Generator>::Output;
struct Reseeding { inner: Inner }

impl Generator for Reseeding {
    type Output = Results;
    fn generate(&self, results: &mut Results) {
        self.inner.generate(results);
    }
}

struct Buffer<G: Generator> {
    values: G::Output,
    generator: G,
}

impl<G: Generator<Output = [u32; N]>, const N: usize> Buffer<G> {
    fn rebuild(&mut self) -> u32 {
        self.generator.generate(&mut self.values);
        self.values[0]
    }
}

struct Reader { buffer: UnsafeCell<Buffer<Reseeding>> }

impl<R> Generator for Core<R> {
    type Output = [u32; 4];
    fn generate(&self, results: &mut Self::Output) {
        *results = [9, 8, 7, 6];
    }
}

fn main() {
    let reader = Reader {
        buffer: UnsafeCell::new(Buffer {
            values: [0; 4],
            generator: Reseeding { inner: Core(0u8) },
        }),
    };
    println!("{}", unsafe { (&mut *reader.buffer.get()).rebuild() });
}
