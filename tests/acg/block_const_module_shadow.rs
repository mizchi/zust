mod checksum {
    pub fn reduce(len: u64) -> u64 {
        let remainder = len % BASE;
        const BASE: u64 = self::BASE as u64;
        println!("{BASE} {}", {
            const BASE: u16 = super::other::BASE as u16 + 1;
            format!("{BASE}")
        });
        remainder
    }
    pub const BASE: u32 = 65_521;
}
mod other {
    pub const BASE: u32 = 16;
}
fn main() {
    println!("{} {}", checksum::reduce(65_522), other::BASE);
}
