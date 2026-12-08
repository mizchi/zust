const fn pick<T: Copy>(_: T) -> u8 {
    match true { true => 2u8, false => 3u16 }
}

struct Test<const N: u8>;

fn main() {
    let _ = Test::<{ pick::<u8>(1) }>;
}
