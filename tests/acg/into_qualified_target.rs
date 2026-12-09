// `<NonZeroUsize as Into<usize>>::into(x)` / `Into::<U>::into(x)`: std's Into to the target the path names (ruzstd)
use std::num::NonZeroUsize;
fn main() {
    let slots: Vec<Option<NonZeroUsize>> = vec![NonZeroUsize::new(5), None];
    let a = slots[0].map(|x| <NonZeroUsize as Into<usize>>::into(x) - 1);
    let b = slots[1].map(|x| <NonZeroUsize as Into<usize>>::into(x) - 1);
    let c: usize = <u8 as Into<usize>>::into(7u8);
    let d: usize = Into::<usize>::into(3u8);
    println!("{:?} {:?} {} {}", a, b, c, d);
}
