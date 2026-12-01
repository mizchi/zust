fn main() {
    let value = 7;
    let _: u8 = value.wrapping_sub(1u8);
}

trait Other { fn wrapping_sub(self, n: u8) -> u8; }
struct S;
impl Other for S { fn wrapping_sub(self, n: u8) -> u8 { n } }
