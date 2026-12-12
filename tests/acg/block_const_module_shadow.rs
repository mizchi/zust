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
    pub struct Record(pub u32);
    pub fn read(ptr: *const &'static Record) -> u32 {
        unsafe {
            let r = *(ptr as *const &'static Record);
            (*(r as *const Record)).0
        }
    }
}
mod other {
    pub const BASE: u32 = 16;
    pub struct Record(pub u32);
}
fn main() {
    println!("{} {}", checksum::reduce(65_522), other::BASE);
    static R: checksum::Record = checksum::Record(23);
    println!("{} {}", checksum::read(&&R), other::Record(29).0);
}
