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

#[repr(C)]
pub struct Pair(u32, u32);

static mut PAIR: Pair = Pair(0, 0);

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    fn give(value: u32) -> Wrapped<u32>;
    fn bump_wrapped(value: Wrapped<u32>) -> Wrapped<u32>;
    fn make_pair(value: Wrapped<u32>) -> Pair;
    fn adjust(pointer: *const u8, count: usize, offset: isize, wide: u64) -> isize;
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

#[unsafe(no_mangle)]
pub extern "C" fn memory32(size: usize, offset: isize, pointer: *const u8, wide: u64) -> usize {
    if offset == -1 && pointer as usize == 0x80000000 && wide > u32::MAX as u64 {
        size + wide as usize
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn call_memory32_from_rust() -> u32 {
    memory32(19, -1, 0x80000000usize as *const u8, 0x1_0000_0017) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn call_memory32_import(address: u64) -> u32 {
    static IMPORT: unsafe extern "C" fn(*const u8, usize, isize, u64) -> isize = adjust;
    let function = std::hint::black_box(IMPORT);
    let result = unsafe { function(address as *const u8, 7, -2, 0x1_0000_0017) };
    if result == -42 { 42 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn bump_nested(value: Wrapped<u32>) -> Wrapped<u32> {
    export(value.0[0].1)
}

#[unsafe(no_mangle)]
pub extern "C" fn call_aggregate_imports() -> u32 {
    let value = unsafe { bump_wrapped(export(40)) };
    let pair = unsafe { make_pair(value) };
    pair.0 + pair.1
}

#[unsafe(no_mangle)]
pub extern "C" fn pair_address() -> *mut Pair {
    &raw mut PAIR
}

#[unsafe(no_mangle)]
pub extern "C" fn export_pair(value: Wrapped<u32>) -> Pair {
    let value = value.0[0].1;
    Pair(value, value + 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn sum_pair(value: Pair) -> u32 {
    value.0 + value.1
}

fn main() {}
