#[derive(Default)]
struct Cell {
    n: u32,
}
fn main() {
    let mut v = vec![Cell { n: 1 }, Cell { n: 2 }];
    v.fill_with(Default::default);
    println!("{} {}", v[0].n, v[1].n);
    let mut i = 1u32;
    v[..].fill_with(|| {
        i += 2;
        Cell { n: i }
    });
    println!("{} {}", v[0].n, v[1].n);
    let mut a = [0u32; 2];
    a.fill_with(|| 7);
    println!("{:?}", a);
}
