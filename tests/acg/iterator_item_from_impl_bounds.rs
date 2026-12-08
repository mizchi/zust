use std::iter;

enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L, R, T> Iterator for Either<L, R>
where
    L: Iterator<Item = T>,
    R: Iterator<Item = T>,
{
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Left(left) => left.next(),
            Self::Right(right) => right.next(),
        }
    }
}

fn collect(include: u8) -> Vec<String> {
    ["first"].into_iter().map(|label| label.to_string())
        .chain(match include {
            0 => Either::Left(iter::empty()),
            1 => Either::Right(iter::once("second".to_string())),
            _ => Either::Right(iter::once("third".to_string())),
        })
        .collect::<Vec<_>>()
}

fn main() {
    println!("{}", collect(0).join(", "));
    println!("{}", collect(1).join(", "));
    println!("{}", collect(2).join(", "));
}
