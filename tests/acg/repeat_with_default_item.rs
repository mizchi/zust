#[derive(Default, Debug)]
struct Cell {
    value: u32,
}
fn main() {
    let mut v = vec![Cell { value: 1 }, Cell { value: 2 }];
    let back: Vec<_> = v
        .splice(0..1, std::iter::repeat_with(Default::default).take(1))
        .collect();
    println!("{} {}", back[0].value, v[0].value);
}
