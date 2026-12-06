struct Generation<C>(C);
struct Encoded<C>(Generation<C>);

trait Packed<C> {
    fn decode(n: C) -> Self;

    fn restore(n: C) -> Self where Self: Sized {
        Self::decode(n)
    }
}

trait Config {
    fn value(n: u32) -> Self;
}

impl Config for u32 {
    fn value(n: u32) -> Self {
        n
    }
}

impl<C: Config> Packed<u32> for Encoded<C> {
    fn decode(n: u32) -> Self {
        Encoded(Generation(C::value(n)))
    }
}

fn generation<C: Config>(n: u32) -> Generation<C> {
    let found = Encoded::restore(n).0;
    found
}

fn main() {
    println!("{}", generation::<u32>(31).0);
}
