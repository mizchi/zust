use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub(crate) struct Source {
    len: u32,
}

impl Source {
    pub fn new(len: u32) -> Self {
        Source { len }
    }
    pub fn len(&self) -> u32 {
        self.len
    }
}
