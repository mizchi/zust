// `std::env::consts` / `std::path::MAIN_SEPARATOR`, beside a program's own constants named like std's.
const UNIX_EPOCH: u8 = 3;
static OS: &str = "mine";

mod m {
    pub const ARCH: u32 = 64;
}
use m::ARCH;

fn main() {
    println!("{} {} {}", UNIX_EPOCH, OS, ARCH);
    println!("[{}] [{}] {}", std::env::consts::EXE_SUFFIX, std::env::consts::EXE_EXTENSION, std::path::MAIN_SEPARATOR);
    println!("{} {}", std::env::consts::FAMILY, !std::env::consts::ARCH.is_empty());
    let t = std::time::UNIX_EPOCH;
    println!("{}", t.elapsed().is_ok());
}
