// `Box<[T]>` / `Box<[T; N]>` and references to them given to fns bounded by IntoIterator
fn total<I: IntoIterator<Item = i32>>(items: I) -> i32 {
    items.into_iter().sum()
}

fn total_ref<'a, I: IntoIterator<Item = &'a i32>>(items: I) -> i32 {
    items.into_iter().copied().sum()
}

fn bump<'a, I: IntoIterator<Item = &'a mut i32>>(items: I) {
    for x in items {
        *x *= 10;
    }
}

fn main() {
    let mut b: Box<[i32]> = vec![1, 2, 3].into_boxed_slice();
    let mut a: Box<[i32; 2]> = Box::new([4, 5]);
    println!("{} {}", total_ref(&b), total_ref(a.iter()));
    bump(&mut b);
    bump(&mut a);
    println!("{:?} {:?}", b, a);
    println!("{} {}", total(b), total(a));
}
