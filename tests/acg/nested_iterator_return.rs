type Outcome<T, E = ()> = Result<T, E>;

enum Choice<L, R> { Left(L), Right(R) }

impl<L, R> Iterator for Choice<L, R>
where
    L: Iterator,
    R: Iterator<Item = L::Item>,
{
    type Item = L::Item;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Left(i) => i.next(),
            Self::Right(i) => i.next(),
        }
    }
}

trait Values: Iterator {}
impl<I: Iterator> Values for I {}

fn branch<F: Fn() -> bool>(bytes: &[u8], empty: F) -> Outcome<impl Values<Item = u8> + '_> {
    Ok(match empty() {
        true => Choice::Right(None.into_iter()),
        false => Choice::Left(bytes.iter().copied()),
    })
}

fn main() {
    for empty in [false, true] {
        println!("{:?}", branch(&[42], || empty).unwrap().next());
    }
}
