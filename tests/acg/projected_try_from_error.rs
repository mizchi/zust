struct Value;
struct Error;

impl TryFrom<u32> for Value {
    type Error = Error;
    fn try_from(_: u32) -> Result<Self, Self::Error> { Err(Error) }
}

impl TryFrom<u64> for Value {
    type Error = Error;
    fn try_from(_: u64) -> Result<Self, Self::Error> { Err(Error) }
}

struct First;
struct Second;

impl From<Error> for First {
    fn from(_: Error) -> Self { First }
}

impl From<Error> for Second {
    fn from(_: Error) -> Self { Second }
}

struct Output(u32);

impl From<First> for Output {
    fn from(_: First) -> Self { Output(1) }
}

impl From<Second> for Output {
    fn from(_: Second) -> Self { Output(2) }
}

fn use_bound<E: Into<Output>>(err: E) -> u32 { err.into().0 }

fn both<A, B>(left: A, right: B) -> (u32, u32)
where
    Value: TryFrom<A> + TryFrom<B>,
    <Value as TryFrom<A>>::Error: Into<First>,
    <Value as TryFrom<B>>::Error: Into<Second>,
{
    let left = match <Value as TryFrom<A>>::try_from(left) {
        Ok(_) => 0,
        Err(err) => use_bound(err.into()),
    };
    let right = match <Value as TryFrom<B>>::try_from(right) {
        Ok(_) => 0,
        Err(err) => use_bound(err.into()),
    };
    (left, right)
}

fn main() {
    assert_eq!(both(0u32, 0u64), (1, 2));
}
