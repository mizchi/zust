fn reads(values: &Vec<Box<u32>>) -> impl Iterator<Item = &u32> {
    values.iter().map(Box::as_ref)
}
fn writes(values: &mut Vec<Box<u32>>) -> impl Iterator<Item = &mut u32> {
    values.iter_mut().map(Box::as_mut)
}
fn main() {
    let mut values = vec![Box::new(3), Box::new(8)];
    for number in writes(&mut values) {
        *number += 1;
    }
    for number in reads(&values) {
        println!("{number}");
    }
}
