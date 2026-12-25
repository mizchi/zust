use std::ops::RangeBounds;

fn remove<R: RangeBounds<usize>>(values: &mut Vec<String>, r: R) -> Vec<String> {
    values.drain(r).collect()
}

fn main() {
    let mut values = vec![
        String::from("first"),
        String::from("second"),
        String::from("last"),
    ];
    let range = 1..=1;
    println!("{:?}", remove(&mut values, range));
    let rest = 1..;
    drop(values.drain(rest));
    println!("{:?}", values);
}
