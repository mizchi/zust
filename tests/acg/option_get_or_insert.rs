struct Value(u8);

impl Drop for Value {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

impl Default for Value {
    fn default() -> Self {
        Value(4)
    }
}

fn make_default<T: Default>() -> T {
    T::default()
}

struct BucketSlice<K, V>([(K, V)]);

impl<K, V> Default for Box<BucketSlice<K, V>> {
    fn default() -> Self {
        panic!("default for buckets was selected for a different Box type")
    }
}

fn main() {
    let mut value = Some(Value(1));
    value.get_or_insert(Value(2)).0 += 10;
    let mut calls = 0;
    value.get_or_insert_with(|| {
        calls += 1;
        Value(3)
    });
    println!("{} {}", value.as_ref().unwrap().0, calls);
    let mut empty = None;
    empty.get_or_insert_with(|| {
        calls += 1;
        Value(5)
    }).0 += 10;
    println!("{} {}", empty.as_ref().unwrap().0, calls);
    let mut defaulted = None::<Value>;
    defaulted.get_or_insert_default().0 += 10;
    println!("{}", defaulted.as_ref().unwrap().0);

    let mut boxed = None::<Box<u32>>;
    *boxed.get_or_insert_with(Box::default).as_mut() += 7;
    let mut integer = None::<u32>;
    println!("{} {}", boxed.as_ref().unwrap(), integer.get_or_insert_with(make_default));
}
