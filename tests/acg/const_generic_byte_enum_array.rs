#[derive(Clone, Copy)]
#[repr(u8)]
enum Byte {
    A = 65,
    B = 66,
}

impl Byte {
    const unsafe fn from_bytes<const N: usize>(bytes: &[u8; N]) -> [Byte; N] {
        unsafe { *(bytes as *const [u8; N] as *const [Byte; N]) }
    }
}

static BYTES: [Byte; 2] = unsafe { Byte::from_bytes(b"AB") };

fn main() {
    println!("{} {}", BYTES[0] as u8, BYTES[1] as u8);
}
