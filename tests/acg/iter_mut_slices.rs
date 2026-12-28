// The slices that `std::slice::IterMut` gives of what is left of it, in a program that does not name `AsRef`
fn rest(v: &mut [String]) -> usize {
    let mut it = v.iter_mut();
    let first = it.next().map(|s| s.len()).unwrap_or(0);
    first + it.as_slice().len()
}

fn main() {
    let mut v = vec![1, 2, 3];
    let mut it = v.iter_mut();
    it.next();
    println!("{:?}", it.as_slice());
    let left = it.into_slice();
    left[0] = 9;
    println!("{} {:?}", left.len(), v);
    println!("{}", rest(&mut [String::from("ab"), String::new()]));
    let mut none: Vec<i32> = Vec::new();
    println!("{:?}", Some(none.iter_mut().as_slice()));
    println!("{:?}", Some(none.iter_mut().into_slice()));
    let mut empty: [u8; 0] = [];
    println!("{:?}", Some(empty.iter_mut().as_slice()));
}
