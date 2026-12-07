#[unsafe(no_mangle)]
pub extern "Rust" fn provided_slice(bytes: &[u8]) -> &[u8] {
    &bytes[1..]
}

mod foreign {
    unsafe extern "Rust" {
        #[link_name = "provided_slice"]
        pub fn suffix(bytes: &[u8]) -> &[u8];
    }
}

fn main() {
    let bytes = [9u8, 7, 5];
    let result = unsafe { foreign::suffix(&bytes) };
    println!("{} {}", result.len(), result[0]);
}
