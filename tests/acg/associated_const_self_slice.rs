const LEN: usize = 3;
struct Desc {
    items: &'static [u8],
}
impl Desc {
    const ARR: [u8; LEN] = [1, 2, 3];
    const L: Self = Self { items: &Self::ARR };
}
fn get() -> &'static [u8] {
    Desc::L.items
}
fn main() {
    println!("{}", get()[2]);
}
