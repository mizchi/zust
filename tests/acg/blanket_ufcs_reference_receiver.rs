trait Count {
    fn count_ones(&self) -> usize;
}
impl<T> Count for T {
    fn count_ones(&self) -> usize {
        std::mem::size_of::<Self>()
    }
}

struct Empty;

fn main() {
    let e = Empty;
    let rr = &&e;
    let ptr_size = std::mem::size_of::<&Empty>();
    println!(
        "{} {} {}",
        Count::count_ones(&&e) == ptr_size,
        Count::count_ones(&rr) == ptr_size,
        Count::count_ones(&&5u8) == ptr_size
    );
    println!("{}", Count::count_ones(&e));
}
