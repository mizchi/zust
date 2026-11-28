fn take(_: *const [u8]) {}

fn main() {
    let x = 5u8;
    let p: *const u8 = &x;
    take(p as *const _);
}
