fn dangling() -> impl Iterator<Item = &'static [u8]> {
    let local = [1u8, 2];
    local.split(|&byte| byte == 0)
}
fn main() { println!("{:?}", dangling().next()); }
