struct P;
trait Make<A, B> {
    fn make(a: A) -> B;
}
impl<T> Make<T, T> for P {
    fn make(a: T) -> T {
        a
    }
}
impl Make<u8, u16> for P {
    fn make(a: u8) -> u16 {
        a as u16 + 1000
    }
}
fn run<F: Fn(u8) -> u16>(f: F) -> u16 {
    f(1)
}

trait Pair<A, B> {
    fn pair(a: A, b: B) -> usize;
}
impl<T> Pair<T, T> for P {
    fn pair(_: T, _: T) -> usize {
        11
    }
}
impl Pair<u8, u16> for P {
    fn pair(_: u8, _: u16) -> usize {
        22
    }
}
fn two<F: Fn(u8, u16) -> usize>(f: F) -> usize {
    f(1, 2)
}

trait Read<A> {
    fn read(a: A) -> u16;
}
impl Read<&u8> for P {
    fn read(_: &u8) -> u16 {
        33
    }
}
impl Read<&mut u8> for P {
    fn read(_: &mut u8) -> u16 {
        44
    }
}
fn borrow<'a, F: Fn(&'a mut u8) -> u16>(x: &'a mut u8, f: F) -> u16 {
    f(x)
}

fn main() {
    println!(
        "{} {} {}",
        run(P::make),
        two(P::pair),
        borrow(&mut 1, P::read)
    );
}
