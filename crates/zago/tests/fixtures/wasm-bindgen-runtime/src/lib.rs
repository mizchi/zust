use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn add(left: u32, right: u32) -> u32 {
    left + right
}

#[wasm_bindgen]
pub fn utf16_len(value: &js_sys::JsString) -> u32 {
    value.length()
}

#[wasm_bindgen]
pub fn echo(value: String) -> String {
    value
}
