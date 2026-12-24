use std::ptr::NonNull;
fn main() {
    let slice: &[u8] = &[1, 2, 3];
    let raw = slice as *const [u8];
    let ptr = NonNull::from(slice);
    let a = format!("{:?}", raw);
    let b = format!("{:?}", ptr);
    println!(
        "{} {} {}",
        a.starts_with("Pointer { addr: 0x"),
        a.ends_with(", metadata: 3 }"),
        a == b
    );
    let p = &raw as *const *const [u8];
    println!(
        "{} {} {}",
        format!("{:?}", p) == format!("{:p}", p),
        format!("{:?}", &raw) == a,
        format!("{:#?}", raw) == format!("{:#?}", ptr)
    );
}
