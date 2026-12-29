//! Constants of a trait's impls for one type that only the trait's arguments tell apart, and those an impl leaves to
//! the trait's default

trait Len<T> {
    const SIZE: usize = 3;
    const NAME: &'static str = "default";
}
struct S;
impl Len<()> for S {}
impl Len<i32> for S {
    const SIZE: usize = 4;
    const NAME: &'static str = "i32";
}
impl Len<u8> for S {
    const SIZE: usize = 5;
}
impl<T> Len<T> for [T; 2] {
    const SIZE: usize = 6;
}

struct Lengths(
    [u8; <S as Len<()>>::SIZE],
    [u8; <S as Len<i32>>::SIZE],
    [u8; <S as Len<u8>>::SIZE],
);
struct Bytes<const N: usize>([u8; N]);
type OneMore = Bytes<{ <S as Len<u8>>::SIZE + 1 }>;

fn of<X, T: Len<X>>() -> (usize, &'static str) {
    (T::SIZE, <T as Len<X>>::NAME)
}

// (an inherent constant goes before the impls')
struct Own;
impl Own {
    const SIZE: usize = 9;
}
impl Len<()> for Own {}
impl Len<i32> for Own {
    const SIZE: usize = 4;
}
struct OwnLengths(
    [u8; Own::SIZE],
    [u8; <Own as Len<()>>::SIZE],
    [u8; <Own as Len<i32>>::SIZE],
);

// (a constant whose type is the argument: the type expected chooses)
trait ToInt<T> {
    const INT: T;
}
struct Z;
impl ToInt<i8> for Z {
    const INT: i8 = -1;
}
impl ToInt<u16> for Z {
    const INT: u16 = 7;
}

// (an argument with a default, and the trait's own methods)
trait Unit<T = u8> {
    const N: usize = 1;
    fn n(&self) -> usize {
        Self::N
    }
    fn qualified(&self) -> usize {
        <Self as Unit<T>>::N
    }
}
impl Unit for S {}
impl Unit<u16> for S {
    const N: usize = 2;
}
impl Unit<u32> for S {
    const N: usize = 3;
}
struct Units(
    [u8; <S as Unit<u16>>::N],
    [u8; <S as Unit<u8>>::N],
    [u8; <S as Unit>::N],
);

fn main() {
    let array: [u8; <S as Len<i32>>::SIZE] = [1; 4];
    println!(
        "{array:?} {} {}",
        std::mem::size_of::<Lengths>(),
        std::mem::size_of::<OneMore>()
    );
    println!(
        "{} {} {}",
        <S as Len<()>>::SIZE,
        <S as Len<i32>>::SIZE,
        <S as Len<u8>>::SIZE
    );
    println!(
        "{} {} {}",
        <S as Len<()>>::NAME,
        <S as Len<i32>>::NAME,
        <S as Len<u8>>::NAME
    );
    println!("{:?} {:?} {:?}", of::<(), S>(), of::<i32, S>(), of::<u8, S>());
    println!("{} {}", <[u8; 2] as Len<u8>>::SIZE, <[u8; 2]>::SIZE);
    println!("{} {} {}", Own::SIZE, <Own as Len<()>>::SIZE, <Own as Len<i32>>::SIZE);
    println!(
        "{} {:?} {:?}",
        std::mem::size_of::<OwnLengths>(),
        of::<(), Own>(),
        of::<i32, Own>()
    );
    let (signed, unsigned): (i8, u16) = (Z::INT, Z::INT);
    println!("{signed} {unsigned} {}", <Z as ToInt<u16>>::INT);
    println!(
        "{} {} {}",
        <S as Unit>::N,
        <S as Unit<u16>>::N,
        std::mem::size_of::<Units>()
    );
    println!(
        "{} {} {}",
        <S as Unit<u8>>::n(&S),
        <S as Unit<u16>>::n(&S),
        <S as Unit<u32>>::n(&S)
    );
    println!("{} {}", <S as Unit<u8>>::qualified(&S), <S as Unit<u32>>::qualified(&S));
}
