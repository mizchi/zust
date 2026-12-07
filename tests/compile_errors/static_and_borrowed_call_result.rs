fn result(value: &u8) -> (&'static str, &u8) { ("label", value) }
fn leak<'a>() -> &'a u8 {
    let value = 1;
    let local = &value;
    let mixed = result(local);
    mixed.1
}
fn main() { let _ = leak(); }
