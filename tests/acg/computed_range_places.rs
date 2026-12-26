fn row(i: usize) -> std::ops::Range<usize> {
    println!("row {i}");
    i..i + 2
}

fn main() {
    let mut data = vec![1, 2, 1, 2];
    let same = data[row(0)] == data[row(2)];
    let less = data[row(0)] < data[row(1)];
    let first = [1, 2];
    let by = |i: usize| i * 2..(i + 1) * 2;
    let different = first[..] != data[by(0)];
    println!("{same} {less} {different}");
    let __exr_rv = 17;
    for n in &mut data[row(1)] {
        *n += 10;
    }
    for n in &data[row(1)] {
        println!("{} {}", n, __exr_rv);
    }
    println!("{:?}", data);
}
