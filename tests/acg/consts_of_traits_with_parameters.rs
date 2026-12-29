// The constants of a trait with parameters: `impl Tr<u8> for S` and `impl Tr<bool> for S` each have their own, and a
// default's value is of the trait's arguments at each use.
use std::marker::PhantomData;

struct S;
struct G<T>(PhantomData<T>);

trait Size {
    const SIZE: usize;
}

impl Size for u8 {
    const SIZE: usize = 1;
}

impl Size for u32 {
    const SIZE: usize = 4;
}

trait Convert<X> {
    const ID: usize;
    const NAME: &'static str = "none";
    const TWICE: usize = Self::ID * 2;

    fn id(&self) -> usize {
        Self::ID + Self::TWICE
    }

    fn name() -> &'static str {
        Self::NAME
    }
}

impl Convert<u8> for S {
    const ID: usize = 1;
    const NAME: &'static str = "byte";
}

impl Convert<bool> for S {
    const ID: usize = 2;
}

impl<T: Size, X: Size> Convert<X> for G<T> {
    const ID: usize = T::SIZE * 10 + X::SIZE;
}

// (a default whose value and type are of the trait's parameters)
trait Table<X: Size, const N: usize> {
    const LEN: usize = X::SIZE * N;
    const ROWS: [usize; N] = [X::SIZE; N];
    const FIRST: Option<X> = None;
}

impl Table<u8, 2> for S {}
impl Table<u32, 3> for S {
    const FIRST: Option<u32> = Some(7);
}

// (one impl: `S::BITS` names it)
trait Width<const N: usize> {
    const BITS: usize = N * 8;
    const WORDS: usize = Self::BITS / 32 + N % 4;
}

impl Width<9> for S {}

// (by a supertrait with arguments)
trait Both: Convert<u8> + Convert<bool> {
    const SUM: usize = <Self as Convert<u8>>::ID * 100 + <Self as Convert<bool>>::ID;
}

impl Both for S {}

fn of_bound<T: Convert<X>, X>() -> usize {
    T::ID * 1000 + T::TWICE
}

fn of_both<T: Convert<u8> + Convert<bool>>() -> (usize, usize) {
    (<T as Convert<u8>>::ID, <T as Convert<bool>>::ID)
}

fn lengths<T: Table<X, N>, X: Size, const N: usize>() -> usize {
    T::ROWS.iter().sum::<usize>() + T::LEN
}

fn kind(n: usize) -> &'static str {
    match n {
        <S as Convert<u8>>::ID => "u8",
        <S as Convert<bool>>::ID => "bool",
        _ => "other",
    }
}

static BOTH: [usize; <S as Convert<bool>>::TWICE] = [<S as Convert<u8>>::ID; <S as Convert<bool>>::TWICE];
const LONG: usize = <S as Table<u32, 3>>::LEN;

fn main() {
    println!("{} {}", <S as Convert<u8>>::ID, <S as Convert<bool>>::ID);
    println!("{} {}", <S as Convert<u8>>::TWICE, <S as Convert<bool>>::TWICE);
    println!("{} {}", <S as Convert<u8>>::NAME, <S as Convert<bool>>::NAME);
    println!("{} {}", Convert::<u8>::id(&S), Convert::<bool>::id(&S));
    println!("{} {}", <S as Convert<u8>>::name(), <S as Convert<bool>>::name());
    println!("{} {}", <G<u8> as Convert<u32>>::ID, <G<u32> as Convert<u8>>::TWICE);
    println!("{} {} {:?}", of_bound::<S, u8>(), of_bound::<S, bool>(), of_both::<S>());
    println!("{} {}", <S as Table<u8, 2>>::LEN, LONG);
    println!("{:?} {:?}", <S as Table<u8, 2>>::ROWS, <S as Table<u32, 3>>::ROWS);
    println!("{:?} {:?}", <S as Table<u8, 2>>::FIRST, <S as Table<u32, 3>>::FIRST);
    println!("{} {}", lengths::<S, u8, 2>(), lengths::<S, u32, 3>());
    println!("{} {}", S::BITS, S::WORDS);
    println!("{}", S::SUM);
    println!("{} {} {}", kind(1), kind(2), kind(3));
    println!("{:?}", BOTH);
    let ids = || (<S as Convert<u8>>::ID, <S as Convert<bool>>::ID);
    println!("{:?}", ids());
}
