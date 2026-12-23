struct Record<T>(T);
struct Count(u32);

fn inspect<T>(_: &T) {
    println!("{}", std::mem::size_of::<T>());
}

fn main() {
    let count: &dyn Fn(_) -> Count = &Count;
    let wrap: &dyn Fn(_) -> Record<u16> = &Record;
    println!("{} {}", count(30).0, wrap(12).0);
    inspect(&Count);
}
