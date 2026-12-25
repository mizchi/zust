fn sum<I: IntoIterator<Item = i32>>(path: I) -> i32 {
    path.into_iter().fold(0, |x, y| x + y)
}

fn main() {
    let x = 2i32;
    let y = 2i32;
    println!("{} {}", std::ptr::eq((&x).max(&y), &y), std::ptr::eq((&x).min(&y), &x));
    let v = vec![2i32, 3];
    println!("{} {}", *v.iter().min().unwrap_or(&1).max(&1), (&x).min(&-3));
    println!("{} {}", (&'a').max(&'b'), (&2f32).min(1.0));

    let mut it = v.into_iter();
    let obj: &mut dyn Iterator<Item = i32> = &mut it;
    println!("{}", sum(obj));
    let mut it = vec![1, 2].into_iter();
    let obj: &mut dyn Iterator<Item = i32> = &mut it;
    println!("{}", obj.into_iter().fold(0, |x, y| x + y));
}
