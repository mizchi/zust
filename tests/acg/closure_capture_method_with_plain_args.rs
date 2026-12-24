#[derive(Clone, Copy)]
pub struct D(u32);
impl D {
    pub fn contains(&self, o: u32) -> bool {
        self.0 & o == o
    }
}
fn b(d: D) -> Vec<&'static str> {
    [(1u32, "Debug"), (2, "Copy")].iter().filter_map(|&(flag, derive)| d.contains(flag).then_some(derive)).collect()
}
fn main() {
    println!("{:?}", b(D(2)));
}
