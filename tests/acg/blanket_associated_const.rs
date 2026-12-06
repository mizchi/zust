trait Layout {
    const ALIGN: usize;
}

impl<T> Layout for T {
    const ALIGN: usize = core::mem::align_of::<T>();
}

fn low_bits<T: ?Sized + Layout>() -> usize {
    (1 << T::ALIGN.trailing_zeros()) - 1
}

fn align<T: Layout>() -> usize {
    <T as Layout>::ALIGN
}

fn main() {
    println!("{} {} {} {}", low_bits::<u8>(), low_bits::<u64>(), align::<u8>(), align::<u64>());
}
