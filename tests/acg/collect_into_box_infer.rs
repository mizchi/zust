// `collect::<Box<_>>()`: std's FromIterator impls for a Box are `Box<[I]>`'s and `Box<str>`'s (of char, &str, String), so
// the item decides (tokio's timer wheel, then `try_into()` a `Box<[Level; N]>`)
#[derive(Debug)]
struct Level { n: usize }
impl Level { fn new(n: usize) -> Level { Level { n } } }
struct Wheel { levels: Box<[Level; 3]> }
fn main() {
    let levels = (0..3).map(Level::new).collect::<Box<_>>();
    let w = Wheel { levels: levels.try_into().unwrap() };
    println!("{:?} {}", w.levels, w.levels[2].n);
    let s = "ab".chars().rev().collect::<Box<str>>();
    println!("{}", s);
    let bad: Box<[u8]> = vec![1u8].into_boxed_slice();
    let r: Result<Box<[u8; 2]>, Box<[u8]>> = bad.try_into();
    println!("{:?}", r.is_err());
}
