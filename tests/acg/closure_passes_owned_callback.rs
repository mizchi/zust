fn apply(mut callback: impl FnMut(u8)) {
    callback(5);
}

fn parser(callback: impl FnMut(u8)) -> impl FnOnce(bool) {
    |empty| {
        if !empty {
            apply(callback);
        }
    }
}

fn main() {
    parser(|value| println!("{value}"))(false);
    let mut received = 0;
    parser(|value| received = value)(false);
    println!("{received}");
}
