trait Bytes {
    fn next(&mut self) -> u8;
}
impl<B: Bytes + ?Sized> Bytes for &mut B {
    fn next(&mut self) -> u8 { (**self).next() }
}
struct Buffer(u8);
impl Bytes for Buffer {
    fn next(&mut self) -> u8 {
        self.0 += 1;
        self.0
    }
}

trait Read: Sized {
    fn read<B: Bytes>(source: &mut B) -> Self;
}
impl Read for u8 {
    fn read<B: Bytes>(source: &mut B) -> Self { source.next() }
}
trait BytesExt {
    fn get<T: Read>(&mut self) -> T;
}
impl<B: Bytes> BytesExt for B {
    fn get<T: Read>(&mut self) -> T { T::read(self) }
}
fn drain(input: &mut dyn Bytes) -> u8 { input.next() }
fn first(buffer: &mut Buffer) -> (u8, u8) {
    let a = buffer.get::<u8>();
    let b = drain(buffer);
    (a, b)
}
trait Drain {
    fn drain(&self, input: &mut dyn Bytes) -> u8;
}

struct Drainer;
impl Drain for Drainer {
    fn drain(&self, input: &mut dyn Bytes) -> u8 { drain(input) }
}

fn bound<D: Drain + ?Sized>(buffer: &mut Buffer, drainer: &D) -> (u8, u8) {
    let a = buffer.get::<u8>();
    let b = drainer.drain(buffer);
    (a, b)
}

fn vtable(buffer: &mut Buffer, drainer: &dyn Drain) -> (u8, u8) {
    let a = buffer.get::<u8>();
    let b = drainer.drain(buffer);
    (a, b)
}

fn pointer(buffer: &mut Buffer, consume: fn(&mut dyn Bytes) -> u8) -> (u8, u8) {
    let a = buffer.get::<u8>();
    let b = consume(buffer);
    (a, b)
}

fn main() {
    let mut buffer = Buffer(4);
    let (a, b) = first(&mut buffer);
    let (c, d) = bound(&mut buffer, &Drainer);
    let (e, f) = vtable(&mut buffer, &Drainer);
    let (g, h) = pointer(&mut buffer, drain);
    println!("{a} {b} {c} {d} {e} {f} {g} {h} {}", buffer.0);
}
