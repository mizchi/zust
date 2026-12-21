use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub(crate) struct Source {
    len: u32,
}

#[wasm_bindgen]
impl Source {
    pub fn new(len: u32) -> Self {
        Source { len }
    }
    pub fn len(&self) -> u32 {
        self.len
    }
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub(super) struct Local {
    len: u32,
}

#[::wasm_bindgen::prelude::wasm_bindgen]
pub(in crate::readable) struct Scoped {
    len: u32,
}
