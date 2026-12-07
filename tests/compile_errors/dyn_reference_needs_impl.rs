trait Value { fn value(&self) -> u32; }
impl Value for u32 { fn value(&self) -> u32 { 1 } }
fn show(value: &dyn Value) { println!("{}", value.value()); }
fn main() {
    let object: &dyn Value = &0u32;
    show(&object);
}
