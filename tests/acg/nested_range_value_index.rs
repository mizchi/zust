use std::ops::Range;

fn scalar(data: &[u8], range: Range<usize>) -> u8 {
    data[range.clone()][0]
}

fn update(data: &mut Vec<u8>, range: Range<usize>) {
    data[range.clone()][0] += 1;
}

fn main() {
    let range = 1..3;
    let mut data = vec![3, 6, 9, 12];
    println!("{} {}", scalar(&data, range.clone()), data[range.clone()][1]);
    update(&mut data, range.clone());
    println!("{:?} {:?}", data, &data[range][..1]);
}
