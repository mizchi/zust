fn run(bit_depth: u8) {
    let i = (0..3usize)
        .rev()
        .flat_map(|idx| {
            (0..8 / bit_depth)
                .map(|i| i * bit_depth)
                .zip(std::iter::repeat(idx))
        })
        .skip(1);
    for (shift, idx) in i {
        println!("{} {}", shift, idx);
    }
}
fn main() {
    run(4)
}
