use std::ops::Bound::{Excluded, Included};

fn update(value: &mut str) {
    let suffix: std::ops::RangeFrom<usize> = 7..;
    value[suffix].make_ascii_uppercase();
    (value[(Included(1), Excluded(3))]).make_ascii_lowercase();
}

fn receiver<'a>(value: &'a mut String, calls: &mut usize) -> &'a mut String {
    *calls += 1;
    value
}

fn upper_bound(calls: &mut usize) -> usize {
    *calls *= 2;
    3
}

fn main() {
    let mut value = String::from("xABéZ!tail");
    let mut calls = 0;
    receiver(&mut value, &mut calls)[..upper_bound(&mut calls)].make_ascii_uppercase();
    update(value.as_mut_str());
    println!("{value} {calls}");

    let mut boxed: Box<str> = String::from("ABé").into_boxed_str();
    boxed[..2].make_ascii_lowercase();
    println!("{}", &*boxed);
}
