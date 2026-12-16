use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn increment(value: u32) -> u32 {
    value + 1
}

#[wasm_bindgen]
pub fn utf16_len(value: &js_sys::JsString) -> u32 {
    value.length()
}

#[wasm_bindgen]
pub fn echo(value: String) -> String {
    value
}
