const TEXT: &str = "section";

#[link_section = "fixture_metadata"]
static FIRST: [u8; TEXT.len()] = match TEXT.as_bytes().first_chunk::<{ TEXT.len() }>() {
    Some(bytes) => *bytes,
    None => panic!(),
};

#[link_section = "fixture_metadata"]
static SECOND: [u8; 8] = match TEXT.as_bytes().first_chunk::<8>() {
    Some(bytes) => *bytes,
    None => *b"fallback",
};

#[link(wasm_import_module = "alpha")]
unsafe extern "C" {
    #[link_name = "same"]
    fn alpha() -> u32;
}

#[link(wasm_import_module = "beta")]
unsafe extern "C" {
    #[link_name = "same"]
    fn beta() -> u32;
}

unsafe extern "C" {
    fn __wasm_call_ctors();
}

fn main() {
    unsafe { __wasm_call_ctors() };
    assert_eq!(unsafe { alpha() + beta() }, 42);
}
