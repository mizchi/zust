// #374: an unsafe trait impl whose trait arguments hold blocks, `HasField<C, F, { ID }, { hash(..) }>`, inside
// `const _: () = { .. };` (zerocopy's derive) is a trait impl, not an inherent one (E0197); a module with a raw name,
// `mod r#ref` (zerocopy), and paths through it
#![allow(non_camel_case_types)]

pub const fn hash(_s: &str) -> i128 { 5 }
pub const STRUCT_VARIANT_ID: i128 = 7;
pub struct value;
pub unsafe trait HasField<C, F, const V: i128, const N: i128> { fn get(&self) -> i128; }
pub struct ManuallyDrop<T: ?Sized>(T);
const _: () = {
    unsafe impl<T: ?Sized>
        HasField<(), value, { STRUCT_VARIANT_ID }, { hash(stringify!(value)) }>
        for ManuallyDrop<T>
    {
        fn get(&self) -> i128 { 1 }
    }
};
fn main() {
    println!("{} {} {}", ManuallyDrop(1u8).get(), r#ref::f(), crate::r#ref::R(4).0);
}
mod r#ref {
    pub fn f() -> u8 {
        3
    }
    pub struct R(pub u8);
}
