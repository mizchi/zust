struct Item;
mod nested {
    pub fn check(_: super::<u32>::Item) {}
}
fn main() {}
