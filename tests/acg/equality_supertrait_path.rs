#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key(u32);

struct Custom(u32);
impl PartialEq for Custom {
    fn eq(&self, other: &Self) -> bool {
        self.0 % 10 == other.0 % 10
    }
}
impl Eq for Custom {}

fn equal<K: Eq>(key: &K, candidate: &K) -> bool {
    let check = || K::eq(key, candidate);
    check()
}

fn main() {
    println!(
        "{} {} {}",
        equal(&7u32, &7),
        equal(&Key(7), &Key(5)),
        equal(&Custom(11), &Custom(21))
    );
}
