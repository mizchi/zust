#![allow(improper_ctypes, improper_ctypes_definitions)]

#[repr(C)]
pub struct Inner((), u32);

pub trait WasmValue {
    type Value;
    type Padding;
}

impl WasmValue for u32 {
    type Value = [Inner; 1];
    type Padding = ();
}

#[repr(C)]
pub struct Wrapped<T: WasmValue>(T::Value, T::Padding);

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    fn give(value: u32) -> Wrapped<u32>;
}

#[unsafe(no_mangle)]
pub extern "C" fn export(value: u32) -> Wrapped<u32> {
    Wrapped([Inner((), value + 1)], ())
}

#[unsafe(no_mangle)]
pub extern "C" fn direct(value: u32) -> u32 {
    export(value).0[0].1
}

#[unsafe(no_mangle)]
pub extern "C" fn imported(value: u32) -> u32 {
    unsafe { give(value) }.0[0].1
}

#[unsafe(no_mangle)]
pub extern "C" fn via_pointer(value: u32) -> u32 {
    fn apply(f: extern "C" fn(u32) -> Wrapped<u32>, value: u32) -> u32 {
        f(value).0[0].1
    }
    apply(export, value)
}

fn main() {}
