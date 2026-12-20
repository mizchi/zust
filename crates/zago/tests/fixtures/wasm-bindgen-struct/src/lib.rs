// `#[wasm_bindgen]` on structs: a `pub(crate)` one in a module of its own file (wasm-streams 0.4.2), and the attribute
// written as a path (dioxus-web 0.7.10's `#[wasm_bindgen::prelude::wasm_bindgen]`), #2296
mod readable;
pub use readable::make;

#[wasm_bindgen::prelude::wasm_bindgen]
pub struct Top {
    n: u32,
}

#[::wasm_bindgen::prelude::wasm_bindgen]
pub(crate) struct Two {
    n: u32,
}

pub fn sum() -> u32 {
    Top { n: 1 }.n + Two { n: 2 }.n + make()
}
