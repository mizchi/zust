mod readable;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn answer(value: u32) -> u32 {
    value + 1
}

fn main() {
    assert_eq!(readable::make(), 3);
    assert_eq!(answer(41), 42);
}
