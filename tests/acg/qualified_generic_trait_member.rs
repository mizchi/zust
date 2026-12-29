use std::marker::PhantomData;

// This blanket impl has the same member name but supplies no information
// about the explicitly qualified projection in IdentifierDeserializer.
trait Dynamic {
    type Deserializer;
}

impl<T> Dynamic for T {
    type Deserializer = PhantomData<T>;
}

trait Error {}
struct Problem;

impl Error for Problem {}
trait Deserializer<'de>: Sized {
    type Error: Error;
    fn read(self) -> u64;
}
trait IntoDeserializer<'de, E: Error = Problem> {
    type Deserializer: Deserializer<'de, Error = E>;
    fn into_deserializer(self) -> Self::Deserializer;
}
struct U64Deserializer<E> {
    value: u64,
    marker: PhantomData<E>,
}

impl<'de, E> IntoDeserializer<'de, E> for u64
where
    E: Error,
{
    type Deserializer = U64Deserializer<E>;
    fn into_deserializer(self) -> U64Deserializer<E> {
        U64Deserializer {
            value: self,
            marker: PhantomData,
        }
    }
}

impl<'de, E: Error> Deserializer<'de> for U64Deserializer<E> {
    type Error = E;
    fn read(self) -> u64 {
        self.value
    }
}

trait IdentifierDeserializer<'de, E: Error> {
    type Deserializer: Deserializer<'de, Error = E>;
    fn from(self) -> Self::Deserializer;
}

impl<'de, E> IdentifierDeserializer<'de, E> for u64
where
    E: Error,
{
    type Deserializer = <u64 as IntoDeserializer<'de, E>>::Deserializer;
    fn from(self) -> Self::Deserializer {
        self.into_deserializer()
    }
}

fn main() {
    let _: <u64 as Dynamic>::Deserializer = PhantomData::<u64>;
    println!(
        "{}",
        <u64 as IdentifierDeserializer<Problem>>::from(5).read()
    );
}
