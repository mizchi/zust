use std::collections::HashMap;

trait ParallelItem {
    type Item: Send;
}

impl<K: Send, V: Send, S> ParallelItem for HashMap<K, V, S> {
    type Item = <HashMap<K, V, S> as IntoIterator>::Item;
}

impl<'a, K: Sync, V: Sync, S> ParallelItem for &'a HashMap<K, V, S> {
    type Item = <&'a HashMap<K, V, S> as IntoIterator>::Item;
}

impl<'a, K: Sync, V: Send, S> ParallelItem for &'a mut HashMap<K, V, S> {
    type Item = <&'a mut HashMap<K, V, S> as IntoIterator>::Item;
}

fn read(item: <&HashMap<u32, u64> as IntoIterator>::Item) -> u64 {
    u64::from(*item.0) + *item.1
}

fn update(item: <&mut HashMap<u32, u64> as IntoIterator>::Item) {
    *item.1 += u64::from(*item.0);
}

fn main() {
    let mut value = 15u64;
    let before = read((&3, &value));
    update((&3, &mut value));
    println!("{} {}", before, value);
}
