use std::ops::{Deref, DerefMut};

fn first<D: Deref<Target = [i32]>>(value: &D) -> i32 {
    value.deref()[0]
}

fn replace_first(value: &mut Vec<i32>) {
    value.deref_mut()[0] = 17;
}

fn main() {
    let mut values = vec![3, 5, 7];
    println!("{} {:?}", first(&values), Deref::deref(&values));
    replace_first(&mut values);
    println!("{:?}", DerefMut::deref_mut(&mut values));
}
