#[wasm_bindgen_macro::wasm_bindgen]
pub fn increment(value: u32) -> u32 {
    value + 1
}

fn main() {
    assert_eq!(increment(41), 42);
}
