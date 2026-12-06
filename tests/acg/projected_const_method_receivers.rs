trait Width {
    const SIZE: usize;
}

struct Bytes;
impl Width for Bytes {
    const SIZE: usize = 4;
}

trait Format {
    type Index: Width;
}

struct Index32;
impl Format for Index32 {
    type Index = Bytes;
}

fn size<F: Format>(len: usize) -> Option<usize> {
    F::Index::SIZE.checked_mul(len)
}

fn narrow<F: Format>() -> Option<u32> {
    u32::try_from(F::Index::SIZE).ok()
}

fn main() {
    println!("{:?} {:?} {:?}", size::<Index32>(8), size::<Index32>(usize::MAX), narrow::<Index32>());
}
